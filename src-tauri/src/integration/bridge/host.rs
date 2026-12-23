use super::direct::{relay_config, DirectHost, DirectLink, DualPath};
use super::messages::{DirectRelay, PathKind, SecretString, CAPABILITY_DIRECT_V1};
use super::operations::{self, OperationCache};
use super::tablet_rpc;
use super::workspace;
use super::{
    connect_relay, next_frame, send_binary, send_text, validate_device_public_key,
    verify_device_challenge, BridgeDevice, BridgeDeviceStore, BridgeIdentity, BridgeIdentityStore,
    BridgeMessage, BridgeOffer, E2eeHandshake, RelayControlMessage, RelayEndpoint, RelayFrame,
    RelayOffer, RpcError, SessionCipher,
};
use crate::core::error::AppError;
#[cfg(not(target_os = "ios"))]
#[cfg(not(target_os = "ios"))]
use crate::features::agent::models::{
    AskUserResponseRequest, ElicitationResponseRequest, PermissionResponseRequest, RunOnceRequest,
};
#[cfg(not(target_os = "ios"))]
use crate::features::agent::{
    service as agent_service, AgentRegistry, AgentRunController, AgentWarmPool, PermissionGate,
    RemoteAgentHosts,
};
use crate::features::markdown::search::{self, VaultSearchArgs};
use crate::features::paper::catalog::papers;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use chrono::Utc;
use crypto_box::aead::rand_core::RngCore;
use crypto_box::PublicKey;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Digest;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, EventId, Listener, Manager};
use tokio::sync::{mpsc, oneshot, watch};

const PAIRING_TIMEOUT: Duration = Duration::from_secs(300);
/// How long a device id or public key that was declined (or whose request
/// timed out) has to wait before the Host accepts another request from it.
const PAIRING_COOLDOWN: Duration = Duration::from_secs(60);
/// Pairing requests waiting for the desktop user at once, across every
/// connection.
const MAX_PENDING_PAIRINGS: usize = 3;
const RECONNECT_DELAY: Duration = Duration::from_secs(2);
const MAX_BRIDGE_READ_BYTES: usize = 256 * 1024;
const FORWARDED_AGENT_EVENTS: [&str; 8] = [
    "agent:stream",
    "agent:completed",
    "agent:failed",
    "agent:tool",
    "agent:plan",
    "agent:usage",
    "agent:status",
    "agent:permission-request",
];

struct ForwardedAgentEvent {
    name: String,
    payload: Value,
    request_scoped: bool,
}

struct AgentEventForwarder {
    app: AppHandle,
    listeners: Vec<EventId>,
    receiver: mpsc::UnboundedReceiver<ForwardedAgentEvent>,
    sender: mpsc::UnboundedSender<ForwardedAgentEvent>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct BridgeFileInfo {
    path: String,
    size: u64,
    modified_at: u64,
    sha256: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct BridgeReadBytesResult {
    file: BridgeFileInfo,
    offset: u64,
    bytes_b64: String,
}

impl AgentEventForwarder {
    fn new(app: &AppHandle) -> Self {
        let (sender, receiver) = mpsc::unbounded_channel();
        let listeners = FORWARDED_AGENT_EVENTS
            .iter()
            .chain(crate::features::writing::remote::FORWARDED_EVENTS.iter())
            .chain(workspace::EVENTS.iter())
            .chain(workspace::VAULT_EVENTS.iter())
            .map(|event_name| {
                let sender = sender.clone();
                let event_name = (*event_name).to_string();
                app.listen_any(event_name.clone(), move |event| {
                    let Ok(payload) = serde_json::from_str(event.payload()) else {
                        return;
                    };
                    let _ = sender.send(ForwardedAgentEvent {
                        name: event_name.clone(),
                        payload,
                        request_scoped: event_name == "agent:registry-changed",
                    });
                })
            })
            .collect();
        Self {
            app: app.clone(),
            listeners,
            receiver,
            sender,
        }
    }

    fn request_sink(&self) -> workspace::AgentEventSink {
        let sender = self.sender.clone();
        Arc::new(move |name, payload| {
            if workspace::EVENTS.contains(&name) {
                let _ = sender.send(ForwardedAgentEvent {
                    name: name.to_owned(),
                    payload,
                    request_scoped: true,
                });
            }
        })
    }
}

impl Drop for AgentEventForwarder {
    fn drop(&mut self) {
        for listener in self.listeners.drain(..) {
            self.app.unlisten(listener);
        }
    }
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PairingRequest {
    pub request_id: String,
    pub device_id: String,
    pub device_name: String,
    pub verification_code: String,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BridgeStatus {
    pub enabled: bool,
    pub online: bool,
    pub server_id: Option<String>,
    /// Empty while sharing is off.
    pub relay_endpoint: String,
    pub host_name: Option<String>,
    pub vault_path: Option<String>,
    pub active_connections: usize,
    /// Transport of each connected device; relay until a direct link attaches.
    pub connections: Vec<BridgeConnectionPath>,
    pub pending_pairings: Vec<PairingRequest>,
    pub last_error: Option<String>,
    /// Stable code of `last_error` when it has one, so the app can show its
    /// own sentence.
    pub last_error_code: Option<String>,
}

/// Transport carrying the traffic of one connected device.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BridgeConnectionPath {
    /// Relay connection id, or offline:<device id> for a LAN session.
    pub id: String,
    /// Kebab-case PathKind: ipv6-direct, ipv4-lan-direct, ipv4-public-direct, iroh-relay or relay.
    pub path: String,
    pub rtt_ms: Option<f64>,
}

impl BridgeConnectionPath {
    fn relay(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            path: "relay".to_owned(),
            rtt_ms: None,
        }
    }

    fn attached(id: &str, kind: PathKind, rtt: std::time::Duration) -> Self {
        Self {
            id: id.to_owned(),
            path: serde_json::to_value(kind)
                .ok()
                .and_then(|value| value.as_str().map(str::to_owned))
                .unwrap_or_else(|| "relay".to_owned()),
            rtt_ms: Some(rtt.as_secs_f64() * 1000.0),
        }
    }
}

impl BridgeStatus {
    fn disabled() -> Self {
        Self {
            enabled: false,
            online: false,
            server_id: None,
            relay_endpoint: String::new(),
            host_name: None,
            vault_path: None,
            active_connections: 0,
            connections: Vec::new(),
            pending_pairings: Vec::new(),
            last_error: None,
            last_error_code: None,
        }
    }
}

pub struct BridgeController {
    runtime: Mutex<Option<HostRuntime>>,
    /// Kept across `stop` and `start`, so a retry that waited through a
    /// restart still gets the first call's result (see `operations`).
    /// Keys name the Vault (`HostShared::vault_id`), so a start on another
    /// Vault needs no clean-up: its calls never meet the old Vault's.
    operations: Arc<Mutex<OperationCache>>,
}

struct HostRuntime {
    shared: Arc<HostShared>,
    stop: watch::Sender<bool>,
}

struct HostShared {
    identity: BridgeIdentity,
    endpoint: RelayEndpoint,
    /// What the relay asks a Host for. Paired devices never need it.
    access_key: Option<String>,
    host_name: String,
    vault_root: PathBuf,
    vault_id: String,
    devices: BridgeDeviceStore,
    device_revoked: watch::Sender<()>,
    tablet_changes: tablet_rpc::Changes,
    state: Mutex<HostState>,
    active_data: Mutex<HashSet<String>>,
    /// Path per Relay connection id (or offline key) once a direct link attaches.
    paths: Mutex<HashMap<String, BridgeConnectionPath>>,
    pairings: Mutex<PairingBook>,
    /// Results of the import and Agent-run RPCs a retry must not repeat. The
    /// controller's, so it outlives this runtime.
    operations: Arc<Mutex<OperationCache>>,
    /// Direct (QUIC) endpoint, bound lazily on the first direct-capable client.
    direct: tokio::sync::OnceCell<Option<DirectHost>>,
}

struct HostState {
    online: bool,
    last_error: Option<String>,
    last_error_code: Option<&'static str>,
}

/// Pairing requests waiting for the desktop user, and the devices that have to
/// wait before they may ask again. Every Relay connection shares one book, so
/// the limits hold across connections.
#[derive(Default)]
struct PairingBook {
    /// Keyed by the Host-generated request id.
    pending: HashMap<String, PendingPairing>,
    /// `device:<id>` or `key:<public key>` -> when that device may ask again.
    cooldown: HashMap<String, std::time::Instant>,
}

struct PendingPairing {
    summary: PairingRequest,
    public_key_b64: String,
    response: oneshot::Sender<bool>,
}

/// Why `begin` refused a request: the text the client shows, and the stable
/// code it localizes by (None where the client needs no sentence of its own).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PairingRefusal {
    code: Option<&'static str>,
    reason: &'static str,
}

impl PairingRefusal {
    const fn other(reason: &'static str) -> Self {
        Self { code: None, reason }
    }
}

struct PairingStarted {
    summary: PairingRequest,
    decision: oneshot::Receiver<bool>,
    /// Earlier requests from the same device id or public key that this one
    /// replaced. Their waiters see the decision channel close.
    replaced: usize,
}

fn cooldown_keys(device_id: &str, public_key_b64: &str) -> [String; 2] {
    [
        String::from("device:") + device_id,
        String::from("key:") + public_key_b64,
    ]
}

/// `NNN-NNN`, shown on both screens so the user can match the request.
fn verification_code() -> String {
    let digits = (1_000_000 + uuid::Uuid::new_v4().as_u128() % 1_000_000).to_string();
    let mut code = String::with_capacity(7);
    code.push_str(&digits[1..4]);
    code.push('-');
    code.push_str(&digits[4..7]);
    code
}

impl PairingBook {
    /// Registers a request. A request from a device id or public key that is
    /// already waiting replaces the old one; a device that was declined (or
    /// timed out) less than `PAIRING_COOLDOWN` ago is refused, and so is a
    /// request beyond `MAX_PENDING_PAIRINGS`. The request id is always the
    /// Host's own, never the client's.
    fn begin(
        &mut self,
        device_id: &str,
        device_name: &str,
        public_key_b64: &str,
        now: std::time::Instant,
    ) -> Result<PairingStarted, PairingRefusal> {
        if device_id.trim().is_empty()
            || device_name.trim().is_empty()
            || public_key_b64.trim().is_empty()
        {
            return Err(PairingRefusal {
                code: Some("pairing_invalid"),
                reason: "Invalid pairing request",
            });
        }
        self.cooldown.retain(|_, until| *until > now);
        if cooldown_keys(device_id, public_key_b64)
            .iter()
            .any(|key| self.cooldown.contains_key(key))
        {
            return Err(PairingRefusal {
                code: Some("pairing_cooldown"),
                reason: "Pairing was declined recently. Wait a minute and try again.",
            });
        }
        let before = self.pending.len();
        self.pending.retain(|_, pending| {
            pending.summary.device_id != device_id && pending.public_key_b64 != public_key_b64
        });
        let replaced = before - self.pending.len();
        if self.pending.len() >= MAX_PENDING_PAIRINGS {
            return Err(PairingRefusal {
                code: Some("pairing_busy"),
                reason: "Too many pairing requests are waiting on the desktop",
            });
        }
        let request_id = String::from("pair_") + &uuid::Uuid::new_v4().simple().to_string();
        let summary = PairingRequest {
            request_id: request_id.clone(),
            device_id: device_id.to_string(),
            device_name: device_name.to_string(),
            verification_code: verification_code(),
        };
        let (response, decision) = oneshot::channel();
        self.pending.insert(
            request_id,
            PendingPairing {
                summary: summary.clone(),
                public_key_b64: public_key_b64.to_string(),
                response,
            },
        );
        Ok(PairingStarted {
            summary,
            decision,
            replaced,
        })
    }

    /// The desktop user's answer. False when the request is no longer waiting.
    fn respond(&mut self, request_id: &str, allowed: bool) -> bool {
        let Some(pending) = self.pending.remove(request_id) else {
            return false;
        };
        let _ = pending.response.send(allowed);
        true
    }

    /// Drops a request whose connection gave up on it. True when it was still
    /// waiting.
    fn cancel(&mut self, request_id: &str) -> bool {
        self.pending.remove(request_id).is_some()
    }

    fn cool_down(&mut self, device_id: &str, public_key_b64: &str, now: std::time::Instant) {
        for key in cooldown_keys(device_id, public_key_b64) {
            self.cooldown.insert(key, now + PAIRING_COOLDOWN);
        }
    }

    fn summaries(&self) -> Vec<PairingRequest> {
        self.pending
            .values()
            .map(|pending| pending.summary.clone())
            .collect()
    }
}

impl BridgeController {
    pub fn new() -> Self {
        Self {
            runtime: Mutex::new(None),
            operations: Arc::new(Mutex::new(OperationCache::default())),
        }
    }

    /// The operation cache every runtime gets. The controller's own, not a
    /// new one, so a retry that waited through a restart still gets the first
    /// call's result. Another Vault's results stay apart by key.
    fn host_operations(&self) -> Arc<Mutex<OperationCache>> {
        Arc::clone(&self.operations)
    }

    pub fn start(
        &self,
        app: AppHandle,
        vault_path: String,
        host_name: String,
        relay_endpoint: &str,
        access_key: Option<String>,
    ) -> Result<BridgeStatus, AppError> {
        let vault_root = crate::core::fs::resolve_vault(&vault_path)?.canonicalize()?;
        let vault_id = agentero_core::features::sync::local::ensure_vault_id(&vault_root)?;
        let host_name = host_name.trim().to_string();
        if host_name.is_empty() {
            return Err(AppError::message("Bridge host name is required"));
        }
        if relay_endpoint.trim().is_empty() {
            return Err(AppError::domain(
                "bridge_relay_not_configured",
                "Set a relay address first",
            ));
        }
        let endpoint = RelayEndpoint::parse(relay_endpoint)?;
        let identity = BridgeIdentityStore::at_default_path().load_or_create()?;
        let operations = self.host_operations();
        let shared = Arc::new(HostShared {
            identity,
            endpoint,
            access_key,
            host_name,
            vault_root,
            vault_id,
            devices: BridgeDeviceStore::at_default_path(),
            device_revoked: watch::channel(()).0,
            tablet_changes: tokio::sync::broadcast::channel(64).0,
            state: Mutex::new(HostState {
                online: false,
                last_error: None,
                last_error_code: None,
            }),
            active_data: Mutex::new(HashSet::new()),
            paths: Mutex::new(HashMap::new()),
            pairings: Mutex::new(PairingBook::default()),
            operations,
            direct: tokio::sync::OnceCell::new(),
        });
        let (stop, receiver) = watch::channel(false);
        let runtime = HostRuntime {
            shared: Arc::clone(&shared),
            stop,
        };

        self.stop()?;
        let mut guard = self
            .runtime
            .lock()
            .map_err(|_| AppError::message("Bridge runtime lock poisoned"))?;
        *guard = Some(runtime);
        drop(guard);

        tauri::async_runtime::spawn(run_control_loop(app, shared, receiver));
        self.status()
    }

    pub fn stop(&self) -> Result<(), AppError> {
        let runtime = self
            .runtime
            .lock()
            .map_err(|_| AppError::message("Bridge runtime lock poisoned"))?
            .take();
        if let Some(runtime) = runtime {
            let _ = runtime.stop.send(true);
        }
        Ok(())
    }

    pub fn status(&self) -> Result<BridgeStatus, AppError> {
        let guard = self
            .runtime
            .lock()
            .map_err(|_| AppError::message("Bridge runtime lock poisoned"))?;
        let Some(runtime) = guard.as_ref() else {
            return Ok(BridgeStatus::disabled());
        };
        let state = runtime
            .shared
            .state
            .lock()
            .map_err(|_| AppError::message("Bridge state lock poisoned"))?;
        let active: Vec<String> = runtime
            .shared
            .active_data
            .lock()
            .map_err(|_| AppError::message("Bridge data lock poisoned"))?
            .iter()
            .cloned()
            .collect();
        let active_connections = active.len();
        let connections: Vec<BridgeConnectionPath> = {
            let paths = runtime
                .shared
                .paths
                .lock()
                .map_err(|_| AppError::message("Bridge path lock poisoned"))?;
            active
                .iter()
                .map(|id| {
                    paths
                        .get(id)
                        .cloned()
                        .unwrap_or_else(|| BridgeConnectionPath::relay(id))
                })
                .chain(
                    paths
                        .iter()
                        .filter(|(key, _)| key.starts_with(OFFLINE_PATH_PREFIX))
                        .map(|(_, path)| path.clone()),
                )
                .collect()
        };
        let pending_pairings = runtime
            .shared
            .pairings
            .lock()
            .map_err(|_| AppError::message("Bridge pairing lock poisoned"))?
            .summaries();
        Ok(BridgeStatus {
            enabled: true,
            online: state.online,
            server_id: Some(runtime.shared.identity.server_id.clone()),
            relay_endpoint: runtime.shared.endpoint.websocket_url().to_string(),
            host_name: Some(runtime.shared.host_name.clone()),
            vault_path: Some(runtime.shared.vault_root.to_string_lossy().into_owned()),
            active_connections,
            connections,
            pending_pairings,
            last_error: state.last_error.clone(),
            last_error_code: state.last_error_code.map(str::to_owned),
        })
    }

    pub fn offer(&self) -> Result<BridgeOffer, AppError> {
        let guard = self
            .runtime
            .lock()
            .map_err(|_| AppError::message("Bridge runtime lock poisoned"))?;
        let runtime = guard
            .as_ref()
            .ok_or_else(|| AppError::message("Remote access is not enabled"))?;
        Ok(BridgeOffer {
            v: 1,
            server_id: runtime.shared.identity.server_id.clone(),
            host_public_key_b64: runtime.shared.identity.public_key_b64.clone(),
            relay: RelayOffer {
                endpoint: relay_endpoint_for_offer(&runtime.shared.endpoint),
            },
            host_name: runtime.shared.host_name.clone(),
            pin: true,
        })
    }

    pub fn respond_to_pairing(&self, request_id: &str, allowed: bool) -> Result<bool, AppError> {
        let guard = self
            .runtime
            .lock()
            .map_err(|_| AppError::message("Bridge runtime lock poisoned"))?;
        let Some(runtime) = guard.as_ref() else {
            return Ok(false);
        };
        let answered = runtime
            .shared
            .pairings
            .lock()
            .map_err(|_| AppError::message("Bridge pairing lock poisoned"))?
            .respond(request_id, allowed);
        Ok(answered)
    }

    pub fn devices(&self) -> Result<Vec<BridgeDevice>, AppError> {
        BridgeDeviceStore::at_default_path().list()
    }

    pub fn revoke_device(&self, device_id: &str) -> Result<bool, AppError> {
        let runtime = self
            .runtime
            .lock()
            .map_err(|_| AppError::message("Bridge runtime lock poisoned"))?;
        let revoked = BridgeDeviceStore::at_default_path().revoke(device_id)?;
        if revoked {
            self.forget_device_operations(device_id);
        }
        if let Some(runtime) = runtime.as_ref().filter(|_| revoked) {
            runtime.shared.device_revoked.send_replace(());
        }
        Ok(revoked)
    }

    /// A removed device's stored results go: if it pairs again, the same id
    /// is a new call. Its calls still running stay (see `operations`).
    fn forget_device_operations(&self, device_id: &str) {
        self.operations
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .forget_device_results(device_id);
    }
}

impl Default for BridgeController {
    fn default() -> Self {
        Self::new()
    }
}

async fn run_control_loop(
    app: AppHandle,
    shared: Arc<HostShared>,
    mut stop: watch::Receiver<bool>,
) {
    if let Some(host) = direct_host(&shared).await {
        match host.take_offline_links() {
            Ok(receiver) => {
                tokio::spawn(run_offline_direct_links(
                    app.clone(),
                    Arc::clone(&shared),
                    host,
                    receiver,
                    stop.clone(),
                ));
            }
            Err(error) => {
                log::warn!(target: "agentero::bridge", "offline direct listener unavailable: {error}")
            }
        }
    }
    loop {
        if *stop.borrow() {
            return;
        }
        let url = match shared
            .endpoint
            .connection_url(&shared.identity.server_id, "server", None)
        {
            Ok(url) => url,
            Err(error) => {
                set_error(&app, &shared, &error);
                return;
            }
        };
        match connect_relay(url, shared.access_key.as_deref()).await {
            Ok(mut socket) => {
                set_online(&app, &shared, true);
                loop {
                    tokio::select! {
                        changed = stop.changed() => {
                            if changed.is_err() || *stop.borrow() {
                                return;
                            }
                        }
                        frame = next_frame(&mut socket) => match frame {
                            Ok(RelayFrame::Text(payload)) => {
                                match serde_json::from_str::<RelayControlMessage>(&payload) {
                                    Ok(RelayControlMessage::Connected { connection_id }) => {
                                        spawn_data_channel(app.clone(), Arc::clone(&shared), connection_id, stop.clone());
                                    }
                                    Ok(RelayControlMessage::Sync { connection_ids, direct_relay }) => {
                                        use_direct_relay(&shared, direct_relay).await;
                                        for connection_id in connection_ids {
                                            spawn_data_channel(app.clone(), Arc::clone(&shared), connection_id, stop.clone());
                                        }
                                    }
                                    Ok(RelayControlMessage::Disconnected { connection_id }) => {
                                        if let Ok(mut active) = shared.active_data.lock() {
                                            active.remove(&connection_id);
                                        }
                                        if let Ok(mut paths) = shared.paths.lock() {
                                            paths.remove(&connection_id);
                                        }
                                    }
                                    Ok(RelayControlMessage::Pong { .. }) => {}
                                    Err(error) => log::warn!(target: "agentero::bridge", "invalid Relay control message: {error}"),
                                }
                            }
                            Ok(RelayFrame::Close) => break,
                            Ok(RelayFrame::Binary(_)) => log::warn!(target: "agentero::bridge", "unexpected binary Relay control frame"),
                            Err(error) => {
                                set_error(&app, &shared, &error);
                                break;
                            }
                        }
                    }
                }
            }
            Err(error) => set_error(&app, &shared, &error),
        }
        set_online(&app, &shared, false);
        tokio::select! {
            _ = tokio::time::sleep(RECONNECT_DELAY) => {}
            changed = stop.changed() => {
                if changed.is_err() || *stop.borrow() {
                    return;
                }
            }
        }
    }
}

async fn run_offline_direct_links(
    app: AppHandle,
    shared: Arc<HostShared>,
    host: DirectHost,
    mut links: mpsc::UnboundedReceiver<super::direct::AuthenticatedDirectLink>,
    mut stop: watch::Receiver<bool>,
) {
    loop {
        tokio::select! {
            changed = stop.changed() => if changed.is_err() || *stop.borrow() { break; },
            link = links.recv() => {
                let Some(link) = link else { break; };
                let key = format!("{OFFLINE_PATH_PREFIX}{}", link.device_id);
                let attached = (link.link.path, link.link.rtt);
                let (app, shared, stop) = (app.clone(), Arc::clone(&shared), stop.clone());
                tokio::spawn(async move {
                    record_path(&app, &shared, &key, Some(attached));
                    run_offline_direct_session(app.clone(), Arc::clone(&shared), link, stop).await;
                    record_path(&app, &shared, &key, None);
                });
            }
        }
    }
    host.close().await;
}

/// Ends a connection once its authenticated device is revoked. Before
/// authentication nothing is bound, so unrelated revocations are ignored.
struct RevocationWatch {
    signal: watch::Receiver<()>,
    device_id: Option<String>,
}

impl RevocationWatch {
    fn new(signal: &watch::Sender<()>) -> Self {
        Self {
            signal: signal.subscribe(),
            device_id: None,
        }
    }

    fn bind(&mut self, device_id: String) {
        self.device_id = Some(device_id);
    }

    /// A bound device must still be listed and not revoked. An unreadable
    /// device store counts as revoked so the check fails closed.
    fn allows(&self, devices: Result<Vec<BridgeDevice>, AppError>) -> bool {
        let Some(device_id) = self.device_id.as_deref() else {
            return true;
        };
        devices.is_ok_and(|devices| {
            devices
                .iter()
                .any(|device| device.device_id == device_id && !device.revoked)
        })
    }

    /// Synchronous gate for messages already read in this loop turn: a
    /// revocation signalled but not yet seen by `select!` still wins.
    fn still_allowed(&self, devices: impl Fn() -> Result<Vec<BridgeDevice>, AppError>) -> bool {
        !self.signal.has_changed().unwrap_or(true) || self.allows(devices())
    }

    /// Resolves when the bound device is revoked (cancel-safe for `select!`).
    async fn revoked(&mut self, devices: impl Fn() -> Result<Vec<BridgeDevice>, AppError>) {
        loop {
            if self.signal.changed().await.is_err() || !self.allows(devices()) {
                return;
            }
        }
    }
}

async fn run_offline_direct_session(
    app: AppHandle,
    shared: Arc<HostShared>,
    authenticated: super::direct::AuthenticatedDirectLink,
    mut stop: watch::Receiver<bool>,
) {
    let cipher = authenticated.cipher;
    let (mut channel, mut inbox) = authenticated.link.into_channel(Arc::clone(&cipher));
    let mut device_revoked = shared.device_revoked.subscribe();
    let still_paired = || {
        shared.devices.list().is_ok_and(|devices| {
            devices
                .iter()
                .any(|device| device.device_id == authenticated.device_id && !device.revoked)
        })
    };
    if !still_paired() {
        return;
    }
    let mut agent_sessions = HashSet::new();
    let mut agent_events = AgentEventForwarder::new(&app);
    let mut tablet_changes = shared.tablet_changes.subscribe();
    let mut compile_jobs = crate::features::writing::remote::CompileSubscriptions::default();
    loop {
        tokio::select! {
            biased;
            changed = stop.changed() => if changed.is_err() || *stop.borrow() { return; },
            changed = device_revoked.changed() => if changed.is_err() || !still_paired() { return; },
            incoming = inbox.recv() => {
                let Some(Ok(message)) = incoming else { return; };
                match message {
                    BridgeMessage::Rpc { id, method, params } => {
                        let result = dispatch_device_rpc(
                            &app,
                            &shared,
                            &authenticated.device_id,
                            &method,
                            params,
                            &agent_events,
                        )
                        .await;
                        compile_jobs.observe_rpc(&method, &result);
                        if matches!(method.as_str(), "agent_run_once" | "agent_load_session") {
                            if let Ok(data) = &result {
                                if let Some(session_id) = data.get("sessionId").and_then(Value::as_str) {
                                    agent_sessions.insert(session_id.to_string());
                                }
                            }
                        }
                        let response = match result {
                            Ok(data) => BridgeMessage::RpcResult { id, ok: true, data: Some(data), error: None },
                            Err(error) => BridgeMessage::RpcResult {
                                id,
                                ok: false,
                                data: None,
                                error: Some(error.into()),
                            },
                        };
                        if channel.send(&cipher, &response).await.is_err() { return; }
                    }
                    BridgeMessage::Ping { ts }
                        if channel.send(&cipher, &BridgeMessage::Pong { ts }).await.is_err() => return,
                    _ => {}
                }
            }
            event = tablet_changes.recv() => {
                let Ok((name, payload)) = event else { continue; };
                let message = BridgeMessage::Event { name: name.to_owned(), payload };
                if channel.send(&cipher, &message).await.is_err() { return; }
            }
            event = agent_events.receiver.recv() => {
                let Some(event) = event else { return; };
                let payload = if event.name.starts_with("compile:") {
                    match compile_jobs.forward(&shared.vault_root, &event.name, &event.payload) {
                        Some(payload) => payload,
                        None => continue,
                    }
                } else if workspace::VAULT_EVENTS.contains(&event.name.as_str()) {
                    let Some(payload) = workspace::scoped_event(&shared.vault_root, &shared.vault_id, &event.name, &event.payload) else { continue; };
                    payload
                } else if event.request_scoped || agent_event_belongs_to_session(&event.payload, &agent_sessions) {
                    event.payload
                } else {
                    continue;
                };
                let message = BridgeMessage::Event { name: event.name, payload };
                if channel.send(&cipher, &message).await.is_err() { return; }
            }
        }
    }
}

fn spawn_data_channel(
    app: AppHandle,
    shared: Arc<HostShared>,
    connection_id: String,
    stop: watch::Receiver<bool>,
) {
    let inserted = shared
        .active_data
        .lock()
        .map(|mut active| active.insert(connection_id.clone()))
        .unwrap_or(false);
    if !inserted {
        return;
    }
    tauri::async_runtime::spawn(async move {
        run_data_channel(app, Arc::clone(&shared), connection_id.clone(), stop).await;
        if let Ok(mut active) = shared.active_data.lock() {
            active.remove(&connection_id);
        }
        if let Ok(mut paths) = shared.paths.lock() {
            paths.remove(&connection_id);
        }
    });
}

async fn run_data_channel(
    app: AppHandle,
    shared: Arc<HostShared>,
    connection_id: String,
    mut stop: watch::Receiver<bool>,
) {
    let url = match shared.endpoint.connection_url(
        &shared.identity.server_id,
        "server",
        Some(&connection_id),
    ) {
        Ok(url) => url,
        Err(error) => {
            set_error(&app, &shared, &error);
            return;
        }
    };
    let Ok(mut socket) = connect_relay(url, shared.access_key.as_deref()).await else {
        return;
    };
    let Ok(RelayFrame::Text(payload)) = next_frame(&mut socket).await else {
        return;
    };
    let Ok(E2eeHandshake::E2eeHello { key }) = serde_json::from_str(&payload) else {
        return;
    };
    let Ok(client_public) = decode_crypto_box_public_key(&key) else {
        return;
    };
    let Ok(host_secret) = shared.identity.secret_key() else {
        return;
    };
    let cipher = Arc::new(SessionCipher::from_keys(&host_secret, &client_public));
    if send_text(
        &mut socket,
        serde_json::to_string(&E2eeHandshake::E2eeReady).unwrap_or_default(),
    )
    .await
    .is_err()
    {
        return;
    }

    let mut authenticated = false;
    let mut revocation = RevocationWatch::new(&shared.device_revoked);
    let mut challenge: Option<(BridgeDevice, Vec<u8>)> = None;
    let mut agent_sessions = HashSet::new();
    let mut compile_jobs = crate::features::writing::remote::CompileSubscriptions::default();
    let mut agent_events = AgentEventForwarder::new(&app);
    let mut tablet_changes = shared.tablet_changes.subscribe();
    // Direct path state. The Relay stays the control channel; `dual` moves
    // sequenced application traffic onto a direct link once one is attached.
    let mut client_direct = false;
    let mut dual = DualPath::new();
    let mut direct_links: Option<mpsc::UnboundedReceiver<DirectLink>> = None;
    let mut ready_link: Option<DirectLink> = None;
    let mut client_attached = false;
    let mut guard = DirectSessionGuard::default();
    let mut offers = 0_u32;
    let mut last_offer: Option<std::time::Instant> = None;
    loop {
        let incoming = tokio::select! {
            changed = stop.changed() => {
                if changed.is_err() || *stop.borrow() {
                    dual.close();
                    return;
                }
                continue;
            }
            () = revocation.revoked(|| shared.devices.list()), if authenticated => {
                log::info!(target: "agentero::bridge", "paired device revoked; closing its connection");
                if let Some(link) = ready_link.take() {
                    link.close(b"revoked");
                }
                dual.close();
                return;
            }
            frame = next_frame(&mut socket) => {
                let Ok(frame) = frame else { dual.close(); return; };
                let RelayFrame::Binary(frame) = frame else { dual.close(); return; };
                let Ok(plaintext) = cipher.decrypt(&frame) else { dual.close(); return; };
                let Ok(message) = serde_json::from_slice::<BridgeMessage>(&plaintext) else { dual.close(); return; };
                message
            }
            direct = dual.recv_direct() => match direct {
                Ok(message) => message,
                Err(error) => {
                    log::info!(target: "agentero::bridge", "direct path lost ({error}); back on Relay");
                    if dual.detach(&mut socket, &cipher).await.is_err() {
                        return;
                    }
                    record_path(&app, &shared, &connection_id, None);
                    continue;
                }
            },
            link = next_direct_link(&mut direct_links) => {
                let Some(link) = link else {
                    direct_links = None;
                    continue;
                };
                if client_attached {
                    client_attached = false;
                    match attach_link(&mut dual, &mut socket, &cipher, link).await {
                        Ok(attached) => record_path(&app, &shared, &connection_id, Some(attached)),
                        Err(_) => return,
                    }
                } else if let Some(old) = ready_link.replace(link) {
                    old.close(b"superseded");
                }
                continue;
            }
            event = tablet_changes.recv(), if authenticated => {
                let Ok((name, payload)) = event else { continue; };
                let message = BridgeMessage::Event { name: name.to_owned(), payload };
                if dual.send(&mut socket, &cipher, message).await.is_err() { return; }
                continue;
            }
            event = agent_events.receiver.recv() => {
                let Some(event) = event else { dual.close(); return; };
                if !authenticated { continue; }
                let payload = if event.name.starts_with("compile:") {
                    match compile_jobs.forward(&shared.vault_root, &event.name, &event.payload) {
                        Some(payload) => payload,
                        None => continue,
                    }
                } else if workspace::VAULT_EVENTS.contains(&event.name.as_str()) {
                    let Some(payload) = workspace::scoped_event(&shared.vault_root, &shared.vault_id, &event.name, &event.payload) else { continue; };
                    payload
                } else if event.request_scoped || agent_event_belongs_to_session(&event.payload, &agent_sessions) {
                    event.payload
                } else {
                    continue;
                };
                let message = BridgeMessage::Event { name: event.name, payload };
                if dual.send(&mut socket, &cipher, message).await.is_err() {
                    return;
                }
                continue;
            }
        };
        let (messages, ack) = dual.on_incoming(incoming);
        if authenticated && !revocation.still_allowed(|| shared.devices.list()) {
            if let Some(link) = ready_link.take() {
                link.close(b"revoked");
            }
            dual.close();
            return;
        }
        if ack && dual.send_ack(&mut socket, &cipher).await.is_err() {
            return;
        }
        for message in messages {
            match message {
                BridgeMessage::Ping { ts }
                    if send_encrypted(&mut socket, &cipher, &BridgeMessage::Pong { ts })
                        .await
                        .is_err() =>
                {
                    return;
                }
                BridgeMessage::PairRequest {
                    request_id: client_request_id,
                    device_id,
                    device_name,
                    device_public_key_b64,
                    capabilities,
                } => {
                    if authenticated {
                        continue;
                    }
                    client_direct = capabilities.iter().any(|c| c == CAPABILITY_DIRECT_V1);
                    // Every refusal ends the connection: one pairing attempt
                    // per connection.
                    if validate_device_public_key(&device_public_key_b64).is_err() {
                        deny_pairing(
                            &mut socket,
                            &cipher,
                            client_request_id,
                            Some("pairing_invalid"),
                            "Invalid pairing request",
                        )
                        .await;
                        dual.close();
                        return;
                    }
                    let started = match shared.pairings.lock() {
                        Ok(mut book) => book.begin(
                            &device_id,
                            &device_name,
                            &device_public_key_b64,
                            std::time::Instant::now(),
                        ),
                        Err(_) => Err(PairingRefusal::other("Bridge pairing lock poisoned")),
                    };
                    let PairingStarted {
                        summary,
                        decision,
                        replaced,
                    } = match started {
                        Ok(started) => started,
                        Err(reason) => {
                            deny_pairing(
                                &mut socket,
                                &cipher,
                                client_request_id,
                                reason.code,
                                reason.reason,
                            )
                            .await;
                            dual.close();
                            return;
                        }
                    };
                    if replaced > 0 {
                        // The replaced request's dialog leaves the desktop.
                        notify_pairings_changed(&app, &shared);
                    }
                    let _ = app.emit("bridge:pair-request", summary.clone());
                    // From here on the Host's own request id names the request.
                    let request_id = summary.request_id.clone();
                    if send_encrypted(
                        &mut socket,
                        &cipher,
                        &BridgeMessage::PairPending {
                            request_id: request_id.clone(),
                            verification_code: summary.verification_code.clone(),
                        },
                    )
                    .await
                    .is_err()
                    {
                        if let Ok(mut book) = shared.pairings.lock() {
                            book.cancel(&request_id);
                        }
                        notify_pairings_changed(&app, &shared);
                        return;
                    }
                    let outcome = wait_for_pairing(
                        &mut socket,
                        &cipher,
                        &shared.pairings,
                        &request_id,
                        decision,
                        &mut stop,
                        PAIRING_TIMEOUT,
                    )
                    .await;
                    match outcome {
                        PairingWait::Answered(true) => {
                            let device = BridgeDevice {
                                device_id,
                                name: device_name,
                                public_key_b64: device_public_key_b64,
                                paired_at: Utc::now(),
                                last_seen_at: Some(Utc::now()),
                                revoked: false,
                            };
                            let bound_device = device.device_id.clone();
                            if shared.devices.upsert(device).is_err() {
                                let _ = send_encrypted(
                                    &mut socket,
                                    &cipher,
                                    &BridgeMessage::PairDenied {
                                        request_id,
                                        reason: "Failed to store device".to_string(),
                                        code: Some("pairing_store_failed".to_string()),
                                    },
                                )
                                .await;
                                return;
                            }
                            authenticated = true;
                            revocation.bind(bound_device);
                            if send_encrypted(
                                &mut socket,
                                &cipher,
                                &BridgeMessage::PairOk { request_id },
                            )
                            .await
                            .is_err()
                            {
                                return;
                            }
                            match finish_authentication(
                                &mut socket,
                                &cipher,
                                &shared,
                                &connection_id,
                                client_direct,
                                &mut guard,
                                &mut dual,
                                &mut offers,
                            )
                            .await
                            {
                                Ok(links) => {
                                    if links.is_some() {
                                        last_offer = Some(std::time::Instant::now());
                                    }
                                    direct_links = links;
                                }
                                Err(_) => return,
                            }
                        }
                        PairingWait::Answered(false) | PairingWait::TimedOut => {
                            if let Ok(mut book) = shared.pairings.lock() {
                                book.cool_down(
                                    &device_id,
                                    &device_public_key_b64,
                                    std::time::Instant::now(),
                                );
                            }
                            if outcome == PairingWait::TimedOut {
                                notify_pairings_changed(&app, &shared);
                            }
                            let (code, reason) = if outcome == PairingWait::TimedOut {
                                (
                                    "pairing_timeout",
                                    "The desktop did not confirm the pairing in time",
                                )
                            } else {
                                ("pairing_declined", "Pairing was not approved")
                            };
                            deny_pairing(&mut socket, &cipher, request_id, Some(code), reason)
                                .await;
                            dual.close();
                            return;
                        }
                        PairingWait::Replaced => {
                            deny_pairing(
                                &mut socket,
                                &cipher,
                                request_id,
                                Some("pairing_replaced"),
                                "A newer pairing request from this device replaced this one",
                            )
                            .await;
                            dual.close();
                            return;
                        }
                        PairingWait::Disconnected | PairingWait::Stopped => {
                            notify_pairings_changed(&app, &shared);
                            dual.close();
                            return;
                        }
                    }
                }
                BridgeMessage::Hello {
                    device_id,
                    capabilities,
                    ..
                } => {
                    client_direct = capabilities.iter().any(|c| c == CAPABILITY_DIRECT_V1);
                    let device = shared.devices.list().ok().and_then(|devices| {
                        devices
                            .into_iter()
                            .find(|device| device.device_id == device_id && !device.revoked)
                    });
                    if let Some(device) = device {
                        let mut nonce = vec![0_u8; 32];
                        crypto_box::aead::OsRng.fill_bytes(&mut nonce);
                        let nonce_b64 = URL_SAFE_NO_PAD.encode(&nonce);
                        challenge = Some((device, nonce));
                        if send_encrypted(
                            &mut socket,
                            &cipher,
                            &BridgeMessage::DeviceChallenge { nonce_b64 },
                        )
                        .await
                        .is_err()
                        {
                            return;
                        }
                    } else {
                        // A device this Host does not know, or revoked: say so,
                        // so the client asks the user to pair again at once
                        // instead of waiting for a `server_info` that never comes.
                        deny_pairing(
                            &mut socket,
                            &cipher,
                            String::new(),
                            Some("unauthorized"),
                            "This device is not paired with this desktop. Pair it again.",
                        )
                        .await;
                        dual.close();
                        return;
                    }
                }
                BridgeMessage::DeviceProof { signature_b64 } => {
                    let Some((device, nonce)) = challenge.take() else {
                        continue;
                    };
                    if verify_device_challenge(&device.public_key_b64, &nonce, &signature_b64)
                        .is_err()
                    {
                        continue;
                    }
                    // `mark_seen` only succeeds for a device that is still
                    // paired, so a revocation between Hello and the proof
                    // refuses the session instead of authenticating it.
                    revocation.bind(device.device_id.clone());
                    if !matches!(shared.devices.mark_seen(&device.device_id), Ok(true)) {
                        dual.close();
                        return;
                    }
                    authenticated = true;
                    match finish_authentication(
                        &mut socket,
                        &cipher,
                        &shared,
                        &connection_id,
                        client_direct,
                        &mut guard,
                        &mut dual,
                        &mut offers,
                    )
                    .await
                    {
                        Ok(links) => {
                            if links.is_some() {
                                last_offer = Some(std::time::Instant::now());
                            }
                            direct_links = links;
                        }
                        Err(_) => return,
                    }
                }
                BridgeMessage::Rpc { id, method, params } => {
                    if !authenticated {
                        let _ = send_rpc_error(
                            &mut socket,
                            &cipher,
                            id,
                            "unauthorized",
                            "Pair this device before using remote access",
                        )
                        .await;
                        continue;
                    }
                    // Authenticated always binds the device; without one there
                    // is no namespace for its operations, so refuse instead of
                    // sharing an empty-string namespace across devices.
                    let Some(device_id) = revocation.device_id.clone() else {
                        let _ = send_rpc_error(
                            &mut socket,
                            &cipher,
                            id,
                            "unauthorized",
                            "Pair this device before using remote access",
                        )
                        .await;
                        continue;
                    };
                    let result = dispatch_device_rpc(
                        &app,
                        &shared,
                        &device_id,
                        &method,
                        params,
                        &agent_events,
                    )
                    .await;
                    compile_jobs.observe_rpc(&method, &result);
                    if matches!(method.as_str(), "agent_run_once" | "agent_load_session") {
                        if let Ok(data) = &result {
                            if let Some(session_id) = data.get("sessionId").and_then(Value::as_str)
                            {
                                agent_sessions.insert(session_id.to_string());
                            }
                        }
                    }
                    let response = match result {
                        Ok(data) => BridgeMessage::RpcResult {
                            id,
                            ok: true,
                            data: Some(data),
                            error: None,
                        },
                        Err(error) => BridgeMessage::RpcResult {
                            id,
                            ok: false,
                            data: None,
                            error: Some(error.into()),
                        },
                    };
                    if dual.send(&mut socket, &cipher, response).await.is_err() {
                        return;
                    }
                }
                BridgeMessage::DirectRetry { reason } => {
                    if !authenticated || !client_direct || guard.host.is_none() {
                        continue;
                    }
                    if last_offer.is_some_and(|at| at.elapsed() < MIN_DIRECT_OFFER_INTERVAL) {
                        continue;
                    }
                    log::debug!(target: "agentero::bridge", "direct retry requested: {reason}");
                    if let Some(link) = ready_link.take() {
                        link.close(b"new offer");
                    }
                    client_attached = false;
                    match send_direct_offer(
                        &mut socket,
                        &cipher,
                        &connection_id,
                        &mut guard,
                        &mut offers,
                    )
                    .await
                    {
                        Ok(links) => direct_links = links,
                        Err(_) => return,
                    }
                    last_offer = Some(std::time::Instant::now());
                }
                BridgeMessage::DirectAnswer {
                    session,
                    endpoint_id: _,
                    candidates,
                } => {
                    log::debug!(target: "agentero::bridge", "direct answer {session}: {} candidates", candidates.len());
                }
                BridgeMessage::DirectResult {
                    session,
                    path,
                    probes,
                } => {
                    let summary: Vec<String> = probes
                        .iter()
                        .map(|p| {
                            format!(
                                "{:?}={}{}",
                                p.path,
                                if p.ok { "ok" } else { "fail" },
                                p.rtt_ms.map(|r| format!("/{r}ms")).unwrap_or_default()
                            )
                        })
                        .collect();
                    log::info!(target: "agentero::bridge", "direct result {session}: {path:?} [{}]", summary.join(", "));
                    if guard.session.as_deref() != Some(session.as_str()) {
                        continue;
                    }
                    if path == PathKind::Relay {
                        if let Some(link) = ready_link.take() {
                            link.close(b"not selected");
                        }
                        continue;
                    }
                    if let Some(link) = ready_link.take() {
                        match attach_link(&mut dual, &mut socket, &cipher, link).await {
                            Ok(attached) => {
                                record_path(&app, &shared, &connection_id, Some(attached))
                            }
                            Err(_) => return,
                        }
                    } else {
                        client_attached = true;
                    }
                }
                _ => {}
            }
        }
    }
}

/// Minimum spacing between two `direct_offer`s on one data channel.
const MIN_DIRECT_OFFER_INTERVAL: Duration = Duration::from_secs(2);

/// Unregisters a data channel's direct session from the shared endpoint when
/// the channel ends or a newer offer replaces it.
#[derive(Default)]
struct DirectSessionGuard {
    host: Option<DirectHost>,
    session: Option<String>,
}

impl DirectSessionGuard {
    fn replace(&mut self, session: String) {
        if let (Some(host), Some(old)) = (&self.host, self.session.take()) {
            host.unregister(&old);
        }
        self.session = Some(session);
    }
}

impl Drop for DirectSessionGuard {
    fn drop(&mut self) {
        if let (Some(host), Some(old)) = (&self.host, self.session.take()) {
            host.unregister(&old);
        }
    }
}

async fn next_direct_link(
    links: &mut Option<mpsc::UnboundedReceiver<DirectLink>>,
) -> Option<DirectLink> {
    match links.as_mut() {
        Some(links) => links.recv().await,
        None => std::future::pending().await,
    }
}

/// The Host's direct endpoint, bound on first use and shared by every data
/// channel of this Host run. `None` when UDP cannot be bound (Relay only).
async fn direct_host(shared: &HostShared) -> Option<DirectHost> {
    shared
        .direct
        .get_or_init(|| async {
            match DirectHost::bind_with_identity(shared.identity.clone(), shared.devices.clone())
                .await
            {
                Ok(host) => {
                    log::info!(
                        target: "agentero::bridge",
                        "direct endpoint bound on {:?}",
                        host.bound()
                    );
                    Some(host)
                }
                Err(error) => {
                    log::warn!(target: "agentero::bridge", "direct endpoint unavailable: {error}");
                    None
                }
            }
        })
        .await
        .clone()
}

/// Points the direct endpoint at the iroh relay the WebSocket relay named.
/// Without one, direct links are left with the local network and public IPv6.
async fn use_direct_relay(shared: &HostShared, relay: Option<DirectRelay>) {
    let Some(host) = direct_host(shared).await else {
        return;
    };
    let relay = relay.and_then(|relay| {
        relay_config(&relay.url, relay.token.as_ref())
            .inspect_err(
                |error| log::warn!(target: "agentero::bridge", "direct relay ignored: {error}"),
            )
            .ok()
    });
    host.set_relay(relay).await;
}

/// Sends a fresh `direct_offer` (new session id + token) on the Relay.
async fn send_direct_offer(
    socket: &mut super::RelaySocket,
    cipher: &Arc<SessionCipher>,
    connection_id: &str,
    guard: &mut DirectSessionGuard,
    offers: &mut u32,
) -> Result<Option<mpsc::UnboundedReceiver<DirectLink>>, AppError> {
    let Some(host) = guard.host.clone() else {
        return Ok(None);
    };
    *offers += 1;
    let session = format!("{connection_id}.{offers}");
    let (token, links) = host.register(&session, Arc::clone(cipher));
    guard.replace(session.clone());
    let candidates = host.candidates();
    let relay = host.relay();
    send_encrypted(
        socket,
        cipher,
        &BridgeMessage::DirectOffer {
            session,
            endpoint_id: host.endpoint_id().to_string(),
            token: SecretString(token),
            relay_url: relay
                .as_ref()
                .map(|relay| relay.url.to_string())
                .unwrap_or_default(),
            relay_token: relay.and_then(|relay| relay.auth_token).map(SecretString),
            candidates,
        },
    )
    .await?;
    Ok(Some(links))
}

/// After pairing or device proof: `server_info` (advertising `direct-v1` when
/// both sides can), then the first `direct_offer`.
#[allow(clippy::too_many_arguments)]
async fn finish_authentication(
    socket: &mut super::RelaySocket,
    cipher: &Arc<SessionCipher>,
    shared: &HostShared,
    connection_id: &str,
    client_direct: bool,
    guard: &mut DirectSessionGuard,
    dual: &mut DualPath,
    offers: &mut u32,
) -> Result<Option<mpsc::UnboundedReceiver<DirectLink>>, AppError> {
    if client_direct && guard.host.is_none() {
        guard.host = direct_host(shared).await;
    }
    let direct = client_direct && guard.host.is_some();
    send_server_info(socket, cipher, shared, direct).await?;
    if !direct {
        return Ok(None);
    }
    dual.sequenced = true;
    send_direct_offer(socket, cipher, connection_id, guard, offers).await
}

async fn attach_link(
    dual: &mut DualPath,
    socket: &mut super::RelaySocket,
    cipher: &Arc<SessionCipher>,
    link: DirectLink,
) -> Result<(PathKind, std::time::Duration), AppError> {
    log::info!(
        target: "agentero::bridge",
        "direct path {:?} attached (rtt {:?})",
        link.path,
        link.rtt
    );
    let attached = (link.path, link.rtt);
    let (channel, inbox) = link.into_channel(Arc::clone(cipher));
    dual.attach(socket, cipher, channel, inbox).await?;
    Ok(attached)
}

fn agent_event_belongs_to_session(payload: &Value, sessions: &HashSet<String>) -> bool {
    payload
        .get("sessionId")
        .and_then(Value::as_str)
        .is_some_and(|session_id| sessions.contains(session_id))
}

/// How a pairing request that was waiting for the desktop user ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PairingWait {
    /// The desktop user allowed (true) or declined (false) it.
    Answered(bool),
    /// A newer request from the same device id or public key took its place.
    Replaced,
    TimedOut,
    /// The client's socket closed or sent something unreadable.
    Disconnected,
    /// The Host is shutting down.
    Stopped,
}

/// Waits for the desktop user's answer while still serving the socket: the
/// Relay pings every 30s and drops a socket that does not answer, so the wait
/// keeps reading frames (`next_frame` answers WebSocket pings) and answers
/// Bridge `ping`s. A request that ends without an answer is removed from the
/// book, so the desktop no longer lists it.
async fn wait_for_pairing<S>(
    socket: &mut agentero_bridge::relay::WebSocketStream<S>,
    cipher: &SessionCipher,
    book: &Mutex<PairingBook>,
    request_id: &str,
    mut decision: oneshot::Receiver<bool>,
    stop: &mut watch::Receiver<bool>,
    timeout: Duration,
) -> PairingWait
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let deadline = tokio::time::sleep(timeout);
    tokio::pin!(deadline);
    let outcome = loop {
        tokio::select! {
            answer = &mut decision => {
                break match answer {
                    Ok(allowed) => PairingWait::Answered(allowed),
                    Err(_) => PairingWait::Replaced,
                };
            }
            () = &mut deadline => break PairingWait::TimedOut,
            changed = stop.changed() => {
                if changed.is_err() || *stop.borrow() {
                    break PairingWait::Stopped;
                }
            }
            frame = next_frame(socket) => match frame {
                Ok(RelayFrame::Binary(frame)) => {
                    let Ok(plaintext) = cipher.decrypt(&frame) else {
                        break PairingWait::Disconnected;
                    };
                    // Nothing but a ping is served before the device is paired.
                    if let Ok(BridgeMessage::Ping { ts }) = serde_json::from_slice(&plaintext) {
                        if send_encrypted(socket, cipher, &BridgeMessage::Pong { ts }).await.is_err() {
                            break PairingWait::Disconnected;
                        }
                    }
                }
                Ok(RelayFrame::Text(_)) => {}
                Ok(RelayFrame::Close) | Err(_) => break PairingWait::Disconnected,
            },
        }
    };
    if matches!(
        outcome,
        PairingWait::TimedOut | PairingWait::Disconnected | PairingWait::Stopped
    ) {
        if let Ok(mut book) = book.lock() {
            book.cancel(request_id);
        }
    }
    outcome
}

/// Makes the desktop re-read the pending pairing requests, so a request that
/// ended without an answer leaves the screen. The pane refreshes its status
/// (and with it `pendingPairings`) on every `bridge:host-status`.
fn notify_pairings_changed(app: &AppHandle, shared: &HostShared) {
    let online = shared
        .state
        .lock()
        .map(|state| state.online)
        .unwrap_or(false);
    let _ = app.emit("bridge:host-status", online);
}

/// Refuses a pairing request and ends the connection: one refusal per
/// connection, so a client cannot keep the desktop busy with new dialogs.
async fn deny_pairing<S>(
    socket: &mut agentero_bridge::relay::WebSocketStream<S>,
    cipher: &SessionCipher,
    request_id: String,
    code: Option<&'static str>,
    reason: &str,
) where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let _ = send_encrypted(
        socket,
        cipher,
        &BridgeMessage::PairDenied {
            request_id,
            reason: reason.to_string(),
            code: code.map(str::to_string),
        },
    )
    .await;
    let _ = socket.close(None).await;
}

async fn send_server_info(
    socket: &mut super::RelaySocket,
    cipher: &SessionCipher,
    shared: &HostShared,
    direct: bool,
) -> Result<(), AppError> {
    let vault_name = shared
        .vault_root
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_string);
    send_encrypted(
        socket,
        cipher,
        &BridgeMessage::ServerInfo {
            server_id: shared.identity.server_id.clone(),
            host_name: shared.host_name.clone(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            vault_name,
            capabilities: if direct {
                vec![CAPABILITY_DIRECT_V1.to_string()]
            } else {
                Vec::new()
            },
        },
    )
    .await
}

async fn send_rpc_error(
    socket: &mut super::RelaySocket,
    cipher: &SessionCipher,
    id: String,
    code: &str,
    message: &str,
) -> Result<(), AppError> {
    send_encrypted(
        socket,
        cipher,
        &BridgeMessage::RpcResult {
            id,
            ok: false,
            data: None,
            error: Some(RpcError {
                code: code.to_string(),
                message: message.to_string(),
            }),
        },
    )
    .await
}

async fn send_encrypted<S>(
    socket: &mut agentero_bridge::relay::WebSocketStream<S>,
    cipher: &SessionCipher,
    message: &BridgeMessage,
) -> Result<(), AppError>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let raw = serde_json::to_vec(message)?;
    send_binary(socket, cipher.encrypt(&raw)?).await
}

/// Dispatches an RPC from an authenticated device. A retried import or Agent
/// run that carries the operation id of an earlier call gets that call's
/// result instead of running again (see `operations`).
async fn dispatch_device_rpc(
    app: &AppHandle,
    shared: &HostShared,
    device_id: &str,
    method: &str,
    mut params: Value,
    events: &AgentEventForwarder,
) -> Result<Value, AppError> {
    match operations::take_operation_id(method, &mut params)? {
        Some(operation_id) => {
            operations::run_once(
                &shared.operations,
                &shared.vault_id,
                device_id,
                &operation_id,
                move || dispatch_rpc(app, shared, method, params, events),
            )
            .await
        }
        None => dispatch_rpc(app, shared, method, params, events).await,
    }
}

async fn dispatch_rpc(
    app: &AppHandle,
    shared: &HostShared,
    method: &str,
    params: Value,
    events: &AgentEventForwarder,
) -> Result<Value, AppError> {
    let vault_root = &shared.vault_root;
    if method == "vault_info" {
        let mut info = workspace::vault_info(vault_root, &shared.vault_id);
        tablet_rpc::add_capabilities(&mut info);
        return Ok(info);
    }
    if let Some(result) =
        workspace::dispatch(app, vault_root, method, &params, || events.request_sink()).await
    {
        return result;
    }
    if let Some(data) =
        tablet_rpc::dispatch(app, vault_root, method, &params, &shared.tablet_changes).await?
    {
        return Ok(data);
    }
    if method.starts_with("agent_") {
        return dispatch_agent_rpc(app, vault_root, method, params).await;
    }
    if method.starts_with("writing_") {
        return crate::features::writing::remote::dispatch(app, vault_root, method, params).await;
    }
    match method {
        "paper_list" => to_value(papers::list_all(vault_root)?),
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        "gdrive_accounts" => to_value(
            agentero_core::features::google_drive::accounts()?
                .into_iter()
                .filter(|account| account.mobile_access)
                .collect::<Vec<_>>(),
        ),
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        "gdrive_list" => {
            use crate::integration::plugins::google_drive;
            use agentero_core::features::google_drive::require_mobile_access;
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Params {
                account_id: String,
                folder_id: Option<String>,
                search: Option<String>,
                page_token: Option<String>,
                /// Absent from older phones: My Drive.
                #[serde(default)]
                scope: Option<agentero_core::features::google_drive::DriveScope>,
            }
            let args: Params = serde_json::from_value(params)?;
            require_mobile_access(&args.account_id)?;
            let page = google_drive::list(
                &args.account_id,
                args.folder_id.as_deref(),
                args.search.as_deref(),
                args.page_token.as_deref(),
                args.scope.unwrap_or_default(),
            )
            .await?;
            require_mobile_access(&args.account_id)?;
            to_value(page)
        }
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        "gdrive_import" => {
            use crate::integration::plugins::google_drive;
            use agentero_core::features::google_drive::require_mobile_access;
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Params {
                account_id: String,
                file_id: String,
            }
            let args: Params = serde_json::from_value(params)?;
            require_mobile_access(&args.account_id)?;
            let prepared = google_drive::prepare_import(&args.account_id, &args.file_id).await?;
            require_mobile_access(&args.account_id)?;
            to_value(google_drive::import_pdf(app, vault_root, prepared).await?)
        }
        "vault_search" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct SearchParams {
                query: String,
                #[serde(default)]
                limit: Option<usize>,
            }
            let args: SearchParams = serde_json::from_value(params)?;
            to_value(search::vault_search(VaultSearchArgs {
                vault_path: vault_root.to_string_lossy().into_owned(),
                query: args.query,
                limit: args.limit,
                ..Default::default()
            })?)
        }
        "vault_read_text" => {
            let path = params
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::message("path is required"))?;
            to_value(legacy_read_text(vault_root, path)?)
        }
        "vault_write_text" => {
            let path = params
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::message("path is required"))?;
            let content = params
                .get("content")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::message("content is required"))?;
            legacy_write_text(vault_root, path, content)?;
            Ok(Value::Null)
        }
        "bridge_file_info" => {
            let path = required_bridge_path(&params)?;
            to_value(bridge_file_info(vault_root, path)?)
        }
        "bridge_paper_pdf_info" => {
            let paper_path = params
                .get("paperPath")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::message("paperPath is required"))?;
            to_value(bridge_paper_pdf_info(vault_root, paper_path)?)
        }
        "bridge_read_bytes" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Params {
                path: String,
                offset: u64,
                #[serde(default)]
                len: Option<usize>,
            }
            let args: Params = serde_json::from_value(params)?;
            let len = args.len.unwrap_or(MAX_BRIDGE_READ_BYTES);
            to_value(bridge_read_bytes(vault_root, &args.path, args.offset, len)?)
        }
        "paper_get" => {
            let path = params.get("path").and_then(Value::as_str);
            let id = params.get("id").and_then(Value::as_str);
            let record = match (path, id) {
                (Some(path), _) if !path.trim().is_empty() => {
                    papers::get_by_path(vault_root, &tablet_rpc::visible_relative(path)?)?
                }
                (_, Some(id)) if !id.trim().is_empty() => papers::get_by_id(vault_root, id)?,
                _ => return Err(AppError::message("path or id is required")),
            }
            .ok_or_else(|| AppError::message("paper not found in catalog"))?;
            to_value(record)
        }
        "paper_set_is_read" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Params {
                path: String,
                is_read: bool,
            }
            let args: Params = serde_json::from_value(params)?;
            let path = tablet_rpc::visible_relative(&args.path)?;
            to_value(papers::set_is_read(vault_root, &path, args.is_read)?)
        }
        "paper_set_tags" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Params {
                path: String,
                tags: Vec<papers::PaperTag>,
            }
            let args: Params = serde_json::from_value(params)?;
            let path = tablet_rpc::visible_relative(&args.path)?;
            to_value(papers::set_tags(vault_root, &path, &args.tags)?)
        }
        _ => Err(AppError::domain(
            "bridge_unsupported",
            "Bridge RPC method is not allowed",
        )),
    }
}

#[cfg(not(target_os = "ios"))]
fn api_service_data<T: Serialize>(result: Result<T, AppError>) -> Result<Value, AppError> {
    to_value(result?)
}

#[cfg(not(target_os = "ios"))]
async fn dispatch_agent_rpc(
    app: &AppHandle,
    vault_root: &Path,
    method: &str,
    params: Value,
) -> Result<Value, AppError> {
    let vault_path = Some(vault_root.to_string_lossy().into_owned());
    match method {
        // Paired clients only see agents switched on in Settings (filtered here on the Host).
        "agent_list_agents" => api_service_data(agent_service::list_enabled_agents(
            app.state::<AgentRegistry>().inner(),
        )),
        "agent_scan_catalog" => api_service_data(agent_service::scan_enabled_catalog(
            app.state::<AgentRegistry>().inner(),
        )),
        "agent_ensure_catalog" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Params {
                template_id: String,
                #[serde(default)]
                set_default: bool,
            }
            let args: Params = serde_json::from_value(params)?;
            api_service_data(agent_service::ensure_catalog(
                app,
                app.state::<AgentRegistry>().inner(),
                &args.template_id,
                args.set_default,
            ))
        }
        "agent_probe_catalog" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Params {
                template_id: String,
            }
            let args: Params = serde_json::from_value(params)?;
            let result = agent_service::probe_catalog(
                app,
                app.state::<AgentRegistry>().inner(),
                &args.template_id,
            )
            .await;
            api_service_data(result)
        }
        "agent_run_once" => {
            let mut request: RunOnceRequest = serde_json::from_value(params)?;
            request.vault_path = vault_path;
            request.hide_from_chat_history = false;
            let window = app
                .get_window("main")
                .or_else(|| app.windows().into_values().next())
                .ok_or_else(|| AppError::message("No desktop window is available for Agent"))?;
            let remote_hosts = app.state::<std::sync::Arc<dyn RemoteAgentHosts>>();
            let result = agent_service::accept_run_once(
                &window,
                app.state::<AgentRegistry>().inner(),
                app.state::<AgentRunController>().inner(),
                app.state::<PermissionGate>().inner(),
                app.state::<crate::features::agent::ElicitationGate>()
                    .inner(),
                app.state::<crate::features::agent::AskUserGate>().inner(),
                remote_hosts.inner().as_ref(),
                request,
            )
            .await;
            api_service_data(result)
        }
        "agent_cancel_run" => {
            let session_id = required_string(&params, "sessionId")?;
            api_service_data(agent_service::cancel_run(
                app.state::<AgentRunController>().inner(),
                &session_id,
            ))
        }
        "agent_steer_run" => {
            let session_id = required_string(&params, "sessionId")?;
            let prompt = required_string(&params, "prompt")?;
            api_service_data(
                agent_service::steer_run(
                    app.state::<AgentRunController>().inner(),
                    &session_id,
                    prompt,
                )
                .await,
            )
        }
        "agent_respond_permission" => {
            let request: PermissionResponseRequest = serde_json::from_value(params)?;
            to_value(agent_service::respond_permission_from(
                app.state::<PermissionGate>().inner(),
                request,
                "bridge-respond-command",
            ))
        }
        "agent_respond_elicitation" => {
            let request: ElicitationResponseRequest = serde_json::from_value(params)?;
            to_value(agent_service::respond_elicitation_from(
                app.state::<crate::features::agent::ElicitationGate>()
                    .inner(),
                request,
                "bridge-respond-command",
            ))
        }
        "agent_respond_ask_user" => {
            let request: AskUserResponseRequest = serde_json::from_value(params)?;
            to_value(agent_service::respond_ask_user(
                app.state::<crate::features::agent::AskUserGate>().inner(),
                request,
            ))
        }
        "agent_list_sessions" => {
            let remote_hosts = app.state::<std::sync::Arc<dyn RemoteAgentHosts>>();
            let result = agent_service::list_sessions(
                app.state::<AgentRegistry>().inner(),
                remote_hosts.inner().as_ref(),
                app.state::<crate::features::agent::AgentWarmGate>().inner(),
                app.state::<Arc<AgentWarmPool>>().inner(),
                app.state::<Arc<crate::features::agent::AgentQueryPool>>()
                    .inner(),
                optional_string(&params, "agentId"),
                vault_path,
                optional_string(&params, "cursor"),
            )
            .await;
            api_service_data(result)
        }
        "agent_load_session" => {
            let session_id = required_string(&params, "sessionId")?;
            let remote_hosts = app.state::<std::sync::Arc<dyn RemoteAgentHosts>>();
            let result = agent_service::load_session(
                app.state::<AgentRegistry>().inner(),
                remote_hosts.inner().as_ref(),
                app.state::<Arc<crate::features::agent::AgentQueryPool>>()
                    .inner(),
                optional_string(&params, "agentId"),
                session_id,
                vault_path,
                None,
            )
            .await;
            api_service_data(result)
        }
        "agent_delete_session" => {
            let session_id = required_string(&params, "sessionId")?;
            let remote_hosts = app.state::<std::sync::Arc<dyn RemoteAgentHosts>>();
            let result = agent_service::delete_session(
                app.state::<AgentRegistry>().inner(),
                remote_hosts.inner().as_ref(),
                app.state::<Arc<AgentWarmPool>>().inner(),
                app.state::<Arc<crate::features::agent::AgentQueryPool>>()
                    .inner(),
                optional_string(&params, "agentId"),
                session_id,
                vault_path,
            )
            .await;
            api_service_data(result)
        }
        _ => Err(AppError::domain(
            "bridge_unsupported",
            "Bridge Agent RPC method is not allowed",
        )),
    }
}

#[cfg(target_os = "ios")]
async fn dispatch_agent_rpc(
    _app: &AppHandle,
    _vault_root: &Path,
    _method: &str,
    _params: Value,
) -> Result<Value, AppError> {
    Err(AppError::domain(
        "bridge_unsupported",
        "Agent runs are available only from the paired desktop Host",
    ))
}

#[cfg(not(target_os = "ios"))]
fn required_string(params: &Value, field: &str) -> Result<String, AppError> {
    params
        .get(field)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(str::to_string)
        .ok_or_else(|| AppError::message(format!("{field} is required")))
}

#[cfg(not(target_os = "ios"))]
fn optional_string(params: &Value, field: &str) -> Option<String> {
    params
        .get(field)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(str::to_string)
}

fn to_value<T: Serialize>(value: T) -> Result<Value, AppError> {
    serde_json::to_value(value).map_err(AppError::from)
}

fn required_bridge_path(params: &Value) -> Result<&str, AppError> {
    params
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| !path.trim().is_empty())
        .ok_or_else(|| AppError::message("path is required"))
}

// Legacy byte/text reads share the tablet path rules: no hidden segments,
// no managed paper files, and no symlinked component anywhere on the path.
fn legacy_read_text(vault_root: &Path, path: &str) -> Result<String, AppError> {
    let (file, _) = tablet_rpc::editable_path(vault_root, path, false)?;
    Ok(fs::read_to_string(file)?)
}

fn legacy_write_text(vault_root: &Path, path: &str, content: &str) -> Result<(), AppError> {
    let (file, _) = tablet_rpc::editable_path(vault_root, path, true)?;
    crate::core::fs::atomic_write(&file, content.as_bytes())?;
    Ok(())
}

fn bridge_file_info(vault_root: &Path, path: &str) -> Result<BridgeFileInfo, AppError> {
    let (file, _) = tablet_rpc::editable_path(vault_root, path, false)?;
    file_info(vault_root, &file)
}

fn bridge_paper_pdf_info(vault_root: &Path, paper_path: &str) -> Result<BridgeFileInfo, AppError> {
    let (paper_dir, _) = tablet_rpc::resolve_relative(vault_root, paper_path, false)?;
    if !paper_dir.is_dir() {
        return Err(AppError::message(
            "paperPath must identify a paper directory",
        ));
    }
    let mut candidates = fs::read_dir(&paper_dir)?
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            !name.starts_with('.')
                && entry.file_type().is_ok_and(|kind| kind.is_file())
                && Path::new(name.as_ref())
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
        })
        .map(|entry| entry.path())
        .collect::<Vec<_>>();
    candidates.sort();
    let file = candidates
        .into_iter()
        .next()
        .ok_or_else(|| AppError::domain("bridge_not_found", "paper has no local PDF"))?;
    file_info(vault_root, &file)
}

fn bridge_read_bytes(
    vault_root: &Path,
    path: &str,
    offset: u64,
    len: usize,
) -> Result<BridgeReadBytesResult, AppError> {
    if !(1..=MAX_BRIDGE_READ_BYTES).contains(&len) {
        return Err(AppError::message(format!(
            "len must be between 1 and {MAX_BRIDGE_READ_BYTES} bytes"
        )));
    }
    let (file, _) = tablet_rpc::editable_path(vault_root, path, false)?;
    let info = file_info(vault_root, &file)?;
    if offset > info.size {
        return Err(AppError::message("offset exceeds file size"));
    }
    let remaining = info.size.saturating_sub(offset);
    let to_read = remaining.min(len as u64) as usize;
    let mut bytes = vec![0; to_read];
    let mut source = fs::File::open(file)?;
    source.seek(SeekFrom::Start(offset))?;
    source.read_exact(&mut bytes)?;
    Ok(BridgeReadBytesResult {
        file: info,
        offset,
        bytes_b64: URL_SAFE_NO_PAD.encode(bytes),
    })
}

fn file_info(vault_root: &Path, file: &Path) -> Result<BridgeFileInfo, AppError> {
    if !file.is_file() {
        return Err(AppError::message("Bridge path must identify a file"));
    }
    let root = vault_root.canonicalize()?;
    let rel = file
        .strip_prefix(root)
        .map_err(|_| AppError::message("Bridge path escapes the Vault"))?
        .to_string_lossy()
        .replace('\\', "/");
    let metadata = fs::metadata(file)?;
    let modified_at = metadata
        .modified()
        .ok()
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default();
    let mut source = fs::File::open(file)?;
    let mut hasher = sha2::Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = source.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        sha2::Digest::update(&mut hasher, &buffer[..count]);
    }
    Ok(BridgeFileInfo {
        path: rel,
        size: metadata.len(),
        modified_at,
        sha256: hex::encode(sha2::Digest::finalize(hasher)),
    })
}

pub(super) fn vault_relative_path(
    vault_root: &Path,
    value: &str,
    writing: bool,
) -> Result<PathBuf, AppError> {
    let relative = Path::new(value.trim());
    if relative.as_os_str().is_empty()
        || relative.is_absolute()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_) | Component::CurDir))
    {
        return Err(AppError::domain(
            "bridge_permission_denied",
            "Bridge paths must be Vault-relative",
        ));
    }
    let root = vault_root.canonicalize()?;
    let candidate = root.join(relative);
    let resolved = if writing {
        let parent = candidate
            .parent()
            .ok_or_else(|| AppError::message("Bridge path has no parent"))?;
        parent.canonicalize()?.join(
            candidate
                .file_name()
                .ok_or_else(|| AppError::message("Bridge path has no file name"))?,
        )
    } else {
        candidate.canonicalize()?
    };
    if !resolved.starts_with(&root) {
        return Err(AppError::domain(
            "bridge_permission_denied",
            "Bridge path escapes the Vault",
        ));
    }
    Ok(resolved)
}

fn decode_crypto_box_public_key(value: &str) -> Result<PublicKey, AppError> {
    let bytes = STANDARD
        .decode(value)
        .map_err(|_| AppError::message("E2EE public key is not valid Base64"))?;
    let bytes: [u8; 32] = bytes
        .try_into()
        .map_err(|_| AppError::message("E2EE public key must contain 32 bytes"))?;
    Ok(PublicKey::from(bytes))
}

fn relay_endpoint_for_offer(endpoint: &RelayEndpoint) -> String {
    let url = endpoint.websocket_url();
    let host = url.host_str().unwrap_or_default();
    match url.port_or_known_default() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    }
}

const OFFLINE_PATH_PREFIX: &str = "offline:";

/// Records or clears one connection path, then nudges the settings page to refresh.
fn record_path(
    app: &AppHandle,
    shared: &HostShared,
    key: &str,
    attached: Option<(PathKind, std::time::Duration)>,
) {
    if let Ok(mut paths) = shared.paths.lock() {
        match attached {
            Some((kind, rtt)) => {
                paths.insert(
                    key.to_owned(),
                    BridgeConnectionPath::attached(key, kind, rtt),
                );
            }
            None => {
                paths.remove(key);
            }
        }
    }
    let online = shared.state.lock().is_ok_and(|state| state.online);
    let _ = app.emit("bridge:host-status", online);
}

fn set_online(app: &AppHandle, shared: &HostShared, online: bool) {
    if let Ok(mut state) = shared.state.lock() {
        state.online = online;
        if online {
            state.last_error = None;
            state.last_error_code = None;
        }
    }
    let _ = app.emit("bridge:host-status", online);
}

fn set_error(app: &AppHandle, shared: &HostShared, error: &AppError) {
    if let Ok(mut state) = shared.state.lock() {
        state.online = false;
        state.last_error = Some(error.to_string());
        state.last_error_code = match error {
            AppError::Domain { code, .. } => Some(code),
            _ => None,
        };
    }
    let _ = app.emit("bridge:host-status", false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_retry_after_the_bridge_restarts_gets_the_kept_result() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let controller = BridgeController::new();
        let runs = AtomicUsize::new(0);
        let import = || {
            operations::run_once(&controller.operations, "vault-a", "tab", "op", || async {
                runs.fetch_add(1, Ordering::SeqCst);
                Ok(serde_json::json!("imported"))
            })
        };
        assert_eq!(
            import().await.expect("first"),
            serde_json::json!("imported")
        );
        // `start` hands every new runtime this same cache, and `stop` leaves it.
        let first = controller.host_operations();
        controller.stop().expect("stop");
        let second = controller.host_operations();
        assert!(Arc::ptr_eq(&first, &controller.operations));
        assert!(Arc::ptr_eq(&second, &controller.operations));
        assert_eq!(
            import().await.expect("retry"),
            serde_json::json!("imported")
        );
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn another_vault_or_a_removed_device_runs_the_same_id_again() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let controller = BridgeController::new();
        let runs = AtomicUsize::new(0);
        let import = |vault: &'static str, device: &'static str| {
            let runs = &runs;
            let operations = controller.host_operations();
            async move {
                operations::run_once(&operations, vault, device, "op", || async {
                    Ok(serde_json::json!(runs.fetch_add(1, Ordering::SeqCst) + 1))
                })
                .await
                .expect("import")
            }
        };
        assert_eq!(import("vault-a", "tab").await, serde_json::json!(1));
        // The same Vault again keeps the result.
        assert_eq!(import("vault-a", "tab").await, serde_json::json!(1));
        // Another Vault: its first call with that id is a new one.
        assert_eq!(import("vault-b", "tab").await, serde_json::json!(2));
        assert_eq!(import("vault-b", "phone").await, serde_json::json!(3));
        // Back in the first Vault, its own result still answers.
        assert_eq!(import("vault-a", "tab").await, serde_json::json!(1));
        // Removing a device forgets only its results, in every Vault.
        controller.forget_device_operations("tab");
        assert_eq!(import("vault-b", "tab").await, serde_json::json!(4));
        assert_eq!(import("vault-a", "tab").await, serde_json::json!(5));
        assert_eq!(import("vault-b", "phone").await, serde_json::json!(3));
    }

    fn begin_for(
        book: &mut PairingBook,
        device: &str,
        key: &str,
    ) -> Result<PairingStarted, PairingRefusal> {
        book.begin(device, "Tablet", key, std::time::Instant::now())
    }

    #[test]
    fn a_second_request_from_the_same_device_replaces_the_first() {
        let mut book = PairingBook::default();
        let mut first = begin_for(&mut book, "tab", "key-a").expect("first");
        assert!(first.summary.request_id.starts_with("pair_"));
        let second = begin_for(&mut book, "tab", "key-b").expect("second");
        assert_eq!(second.replaced, 1);
        assert_ne!(first.summary.request_id, second.summary.request_id);
        // The first waiter sees its decision channel close (`Replaced`).
        assert!(matches!(
            first.decision.try_recv(),
            Err(oneshot::error::TryRecvError::Closed)
        ));
        let waiting: Vec<_> = book
            .summaries()
            .into_iter()
            .map(|summary| summary.request_id)
            .collect();
        assert_eq!(waiting, vec![second.summary.request_id.clone()]);
        // The same public key under another device id replaces it too.
        let third = begin_for(&mut book, "tab-2", "key-b").expect("third");
        assert_eq!(third.replaced, 1);
        assert_eq!(book.summaries().len(), 1);
        assert!(!book.respond(&first.summary.request_id, true));
        assert!(book.respond(&third.summary.request_id, true));
        assert!(book.summaries().is_empty());
    }

    #[test]
    fn waiting_requests_are_capped_and_named_by_the_host() {
        let mut book = PairingBook::default();
        let started: Vec<_> = [("dev-0", "key-0"), ("dev-1", "key-1"), ("dev-2", "key-2")]
            .into_iter()
            .map(|(device, key)| begin_for(&mut book, device, key).expect("begin"))
            .collect();
        assert_eq!(started.len(), MAX_PENDING_PAIRINGS);
        let ids: HashSet<_> = started
            .iter()
            .map(|started| started.summary.request_id.clone())
            .collect();
        assert_eq!(ids.len(), MAX_PENDING_PAIRINGS);
        assert_eq!(
            begin_for(&mut book, "dev-3", "key-3")
                .err()
                .map(|refusal| refusal.code),
            Some(Some("pairing_busy"))
        );
        assert!(book.respond(&started[0].summary.request_id, false));
        assert!(begin_for(&mut book, "dev-3", "key-3").is_ok());
        assert!(begin_for(&mut book, "", "key-4").is_err());
    }

    #[test]
    fn a_declined_device_waits_a_minute_before_it_may_ask_again() {
        let mut book = PairingBook::default();
        let now = std::time::Instant::now();
        let started = book.begin("tab", "Tablet", "key-a", now).expect("begin");
        assert!(book.respond(&started.summary.request_id, false));
        book.cool_down("tab", "key-a", now);
        let soon = now + Duration::from_secs(59);
        assert_eq!(
            book.begin("tab", "Tablet", "key-new", soon)
                .err()
                .map(|refusal| refusal.code),
            Some(Some("pairing_cooldown"))
        );
        assert!(book.begin("other", "Tablet", "key-a", soon).is_err());
        assert!(book.begin("other", "Tablet", "key-b", soon).is_ok());
        let later = now + PAIRING_COOLDOWN + Duration::from_secs(1);
        assert!(book.begin("tab", "Tablet", "key-a", later).is_ok());
    }

    type TestSocket = agentero_bridge::relay::WebSocketStream<tokio::io::DuplexStream>;

    /// The Host end and the Relay end of one data channel, in memory.
    async fn socket_pair() -> (TestSocket, TestSocket) {
        use agentero_bridge::relay::{Role, WebSocketStream};
        let (host, relay) = tokio::io::duplex(64 * 1024);
        (
            WebSocketStream::from_raw_socket(host, Role::Client, None).await,
            WebSocketStream::from_raw_socket(relay, Role::Server, None).await,
        )
    }

    fn test_cipher() -> SessionCipher {
        let left = crypto_box::SecretKey::generate(&mut crypto_box::aead::OsRng);
        let right = crypto_box::SecretKey::generate(&mut crypto_box::aead::OsRng);
        SessionCipher::from_keys(&left, &right.public_key())
    }

    /// Starts one request and waits for it on `host`, as the data channel does.
    fn spawn_wait(
        mut host: TestSocket,
        book: &Arc<Mutex<PairingBook>>,
    ) -> (
        String,
        watch::Sender<bool>,
        tokio::task::JoinHandle<PairingWait>,
    ) {
        let started = book
            .lock()
            .unwrap()
            .begin("tab", "Tablet", "key-a", std::time::Instant::now())
            .expect("begin");
        let request_id = started.summary.request_id.clone();
        let decision = started.decision;
        let (stop_tx, mut stop) = watch::channel(false);
        let book = Arc::clone(book);
        let id = request_id.clone();
        let waiter = tokio::spawn(async move {
            let cipher = test_cipher();
            wait_for_pairing(
                &mut host,
                &cipher,
                &book,
                &id,
                decision,
                &mut stop,
                PAIRING_TIMEOUT,
            )
            .await
        });
        (request_id, stop_tx, waiter)
    }

    #[tokio::test(start_paused = true)]
    async fn a_pairing_wait_keeps_answering_relay_pings() {
        use agentero_bridge::relay::Message;
        use futures_util::{SinkExt, StreamExt};
        let (host, mut relay) = socket_pair().await;
        let book = Arc::new(Mutex::new(PairingBook::default()));
        let (request_id, _stop, waiter) = spawn_wait(host, &book);
        // The test Relay runs relay.mjs's heartbeat: every 30s it terminates
        // a socket that sent no pong since the previous ping (`isAlive`),
        // then pings again. 4 rounds take the wait well past 60s.
        let mut alive = true;
        let mut tick = tokio::time::Instant::now() + Duration::from_secs(30);
        for round in 1..=4_u8 {
            loop {
                match tokio::time::timeout_at(tick, relay.next()).await {
                    Err(_) => break,
                    Ok(Some(Ok(Message::Pong(_)))) => alive = true,
                    Ok(Some(Ok(_))) => {}
                    Ok(_) => panic!("the Host closed its socket in round {round}"),
                }
            }
            assert!(alive, "the Relay would terminate the Host in round {round}");
            alive = false;
            relay
                .send(Message::Ping(vec![round].into()))
                .await
                .expect("ping");
            tick += Duration::from_secs(30);
        }
        // The last ping must be answered before the next heartbeat too.
        while !alive {
            match tokio::time::timeout_at(tick, relay.next()).await {
                Ok(Some(Ok(Message::Pong(_)))) => alive = true,
                Ok(Some(Ok(_))) => {}
                _ => panic!("the Relay would terminate the Host after the last ping"),
            }
        }
        assert_eq!(
            book.lock().unwrap().summaries().len(),
            1,
            "the request expired"
        );
        assert!(book.lock().unwrap().respond(&request_id, true));
        assert_eq!(waiter.await.unwrap(), PairingWait::Answered(true));
    }

    #[tokio::test(start_paused = true)]
    async fn a_pairing_request_leaves_the_book_when_its_socket_closes() {
        let (host, mut relay) = socket_pair().await;
        let book = Arc::new(Mutex::new(PairingBook::default()));
        let (_request_id, _stop, waiter) = spawn_wait(host, &book);
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert_eq!(book.lock().unwrap().summaries().len(), 1);
        // The client gave up (a retry disconnects the old socket first).
        relay.close(None).await.expect("close");
        assert_eq!(waiter.await.unwrap(), PairingWait::Disconnected);
        assert!(book.lock().unwrap().summaries().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn an_unanswered_pairing_request_times_out_and_leaves_the_book() {
        let (host, _relay) = socket_pair().await;
        let book = Arc::new(Mutex::new(PairingBook::default()));
        let (_request_id, _stop, waiter) = spawn_wait(host, &book);
        assert_eq!(waiter.await.unwrap(), PairingWait::TimedOut);
        assert!(book.lock().unwrap().summaries().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_replaced_pairing_request_ends_its_wait() {
        let (host, _relay) = socket_pair().await;
        let book = Arc::new(Mutex::new(PairingBook::default()));
        let (_request_id, _stop, waiter) = spawn_wait(host, &book);
        tokio::time::sleep(Duration::from_secs(1)).await;
        let newer = begin_for(&mut book.lock().unwrap(), "tab", "key-a").expect("newer");
        assert_eq!(newer.replaced, 1);
        assert_eq!(waiter.await.unwrap(), PairingWait::Replaced);
        let waiting: Vec<_> = book
            .lock()
            .unwrap()
            .summaries()
            .into_iter()
            .map(|summary| summary.request_id)
            .collect();
        assert_eq!(waiting, vec![newer.summary.request_id]);
    }

    #[test]
    fn handshake_public_key_accepts_relay_wire_format() {
        let key = decode_crypto_box_public_key("+/v7+/v7+/v7+/v7+/v7+/v7+/v7+/v7+/v7+/v7+/s=")
            .expect("decode standard padded Base64");
        assert_eq!(key.as_bytes(), &[251; 32]);
        assert!(decode_crypto_box_public_key(&STANDARD.encode([0; 31])).is_err());
        assert!(decode_crypto_box_public_key(&URL_SAFE_NO_PAD.encode([251; 32])).is_err());
    }

    #[test]
    fn rpc_path_rejects_parent_directory_escape() {
        let vault =
            std::env::temp_dir().join(format!("agentero-bridge-rpc-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&vault).expect("create vault");
        assert!(vault_relative_path(&vault, "../secrets.txt", false).is_err());
        fs::remove_dir_all(vault).expect("clean vault");
    }

    fn device(device_id: &str, revoked: bool) -> BridgeDevice {
        BridgeDevice {
            device_id: device_id.to_string(),
            name: device_id.to_string(),
            public_key_b64: String::new(),
            paired_at: Utc::now(),
            last_seen_at: None,
            revoked,
        }
    }

    #[tokio::test]
    async fn revoking_the_bound_device_ends_its_connection() {
        let (signal, _keep) = watch::channel(());
        let devices = Arc::new(Mutex::new(vec![
            device("phone", false),
            device("tablet", false),
        ]));
        let list = {
            let devices = Arc::clone(&devices);
            move || Ok(devices.lock().unwrap().clone())
        };
        let mut watch = RevocationWatch::new(&signal);
        watch.bind("phone".into());
        assert!(watch.still_allowed(&list));

        // Revoking a different device must not close this connection.
        devices.lock().unwrap()[1].revoked = true;
        signal.send_replace(());
        assert!(watch.still_allowed(&list));
        let wait = tokio::time::timeout(Duration::from_millis(50), watch.revoked(&list)).await;
        assert!(
            wait.is_err(),
            "unrelated revocation must not end the session"
        );

        // Revoking the bound device ends it, and the synchronous gate agrees
        // even before `select!` has observed the signal.
        devices.lock().unwrap()[0].revoked = true;
        signal.send_replace(());
        assert!(!watch.still_allowed(&list));
        tokio::time::timeout(Duration::from_secs(1), watch.revoked(&list))
            .await
            .expect("revocation ends the session");
    }

    #[test]
    fn revocation_check_fails_closed() {
        let (signal, _keep) = watch::channel(());
        let mut watch = RevocationWatch::new(&signal);
        // Unauthenticated connections are not bound to any device yet.
        assert!(watch.allows(Err(AppError::message("unreadable"))));
        watch.bind("phone".into());
        assert!(!watch.allows(Err(AppError::message("unreadable"))));
        assert!(!watch.allows(Ok(Vec::new())));
        assert!(!watch.allows(Ok(vec![device("phone", true)])));
        assert!(watch.allows(Ok(vec![device("phone", false)])));
    }

    #[test]
    fn legacy_rpcs_refuse_hidden_and_managed_paths() {
        let root = tempfile::tempdir().expect("create vault");
        let vault = root.path();
        for dir in [".agents/skills/demo", ".agentero", ".git", "papers/p/marks"] {
            fs::create_dir_all(vault.join(dir)).expect("create dir");
        }
        let skill = vault.join(".agents/skills/demo/SKILL.md");
        fs::write(&skill, "original skill").expect("write skill");
        fs::write(vault.join(".agentero/catalog.sqlite"), b"SQLite").expect("write catalog");
        fs::write(vault.join("papers/p/metadata.json"), "{}").expect("write metadata");

        for blocked in [
            ".agents/skills/demo/SKILL.md",
            ".agents/skills/new/SKILL.md",
            ".agentero/catalog.sqlite",
            ".agentero/injected.md",
            ".git/config",
            "papers/p/metadata.json",
            "papers/p/marks/annotations.json",
            "papers\\p\\.hidden.md",
        ] {
            assert!(
                legacy_write_text(vault, blocked, "injected").is_err(),
                "write {blocked}"
            );
            assert!(legacy_read_text(vault, blocked).is_err(), "read {blocked}");
            assert!(bridge_file_info(vault, blocked).is_err(), "info {blocked}");
            assert!(
                bridge_read_bytes(vault, blocked, 0, 1).is_err(),
                "bytes {blocked}"
            );
        }
        assert_eq!(fs::read_to_string(&skill).unwrap(), "original skill");
        assert!(!vault.join(".agentero/injected.md").exists());
        assert!(!vault.join(".agents/skills/new").exists());
        assert!(!vault.join("papers/p/marks/annotations.json").exists());
        assert_eq!(
            fs::read_to_string(vault.join("papers/p/metadata.json")).unwrap(),
            "{}"
        );

        legacy_write_text(vault, "papers/p/NOTES.md", "notes").expect("write visible notes");
        assert_eq!(
            legacy_read_text(vault, "papers/p/NOTES.md").unwrap(),
            "notes"
        );
    }

    #[test]
    fn paper_pdf_discovery_skips_hidden_files_and_hidden_folders() {
        let root = tempfile::tempdir().expect("create vault");
        let vault = root.path();
        fs::create_dir_all(vault.join("papers/p")).expect("create paper");
        fs::create_dir_all(vault.join(".agentero/p")).expect("create hidden paper");
        fs::write(vault.join("papers/p/.a.pdf"), b"%PDF hidden").expect("write hidden pdf");
        fs::write(vault.join(".agentero/p/x.pdf"), b"%PDF").expect("write pdf");
        assert!(bridge_paper_pdf_info(vault, "papers/p").is_err());
        assert!(bridge_paper_pdf_info(vault, ".agentero/p").is_err());
        fs::write(vault.join("papers/p/b.pdf"), b"%PDF visible").expect("write pdf");
        assert_eq!(
            bridge_paper_pdf_info(vault, "papers/p").unwrap().path,
            "papers/p/b.pdf"
        );
    }

    #[test]
    fn relay_offer_keeps_the_explicit_secure_port() {
        let endpoint = RelayEndpoint::parse("relay.example.com:2054").expect("parse endpoint");
        assert_eq!(
            relay_endpoint_for_offer(&endpoint),
            "relay.example.com:2054"
        );
    }

    #[test]
    fn bridge_pdf_reads_vault_relative_chunks_with_metadata() {
        let vault =
            std::env::temp_dir().join(format!("agentero-bridge-pdf-{}", uuid::Uuid::new_v4()));
        let paper_dir = vault.join("papers/example");
        fs::create_dir_all(&paper_dir).expect("create paper dir");
        fs::write(paper_dir.join("source.pdf"), b"%PDF-1.7 bridge test")
            .expect("write fixture PDF");

        let info = bridge_paper_pdf_info(&vault, "papers/example").expect("discover PDF");
        assert_eq!(info.path, "papers/example/source.pdf");
        assert_eq!(info.size, 20);
        assert!(!info.sha256.is_empty());

        let chunk = bridge_read_bytes(&vault, &info.path, 5, 4).expect("read PDF chunk");
        assert_eq!(chunk.file.path, info.path);
        assert_eq!(chunk.offset, 5);
        assert_eq!(
            URL_SAFE_NO_PAD
                .decode(chunk.bytes_b64)
                .expect("decode chunk"),
            b"1.7 "
        );
        assert!(bridge_read_bytes(&vault, "../source.pdf", 0, 1).is_err());
        assert!(bridge_read_bytes(&vault, &info.path, 0, MAX_BRIDGE_READ_BYTES + 1).is_err());

        fs::remove_dir_all(vault).expect("clean vault");
    }

    #[test]
    fn agent_events_only_forward_for_the_requesting_session() {
        let sessions = HashSet::from(["session_remote".to_string()]);
        assert!(agent_event_belongs_to_session(
            &serde_json::json!({"sessionId": "session_remote"}),
            &sessions,
        ));
        assert!(!agent_event_belongs_to_session(
            &serde_json::json!({"sessionId": "session_other"}),
            &sessions,
        ));
        assert!(!agent_event_belongs_to_session(
            &serde_json::json!({}),
            &sessions
        ));
    }
}
