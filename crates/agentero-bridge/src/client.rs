use crate::direct::{probe_offer, relay_config, retry_delay, DirectLink, DualPath, OfferTarget};
use crate::messages::{PathKind, PathProbe, RpcError, CAPABILITY_DIRECT_V1};
use crate::{
    connect_relay, next_frame, send_binary, send_text, BridgeClientIdentity,
    BridgeClientIdentityStore, BridgeClientProfile, BridgeClientProfileStore, BridgeMessage,
    BridgeOffer, E2eeHandshake, RelayEndpoint, RelayFrame, SessionCipher,
};
use agentero_core::error::AppError;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use crypto_box::{PublicKey, SecretKey};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::broadcast;
use tokio::sync::{mpsc, oneshot, watch};

const RECONNECT_DELAY: Duration = Duration::from_secs(2);
/// RPCs a paired session holds while the Host is still checking its proof.
const MAX_QUEUED_RPCS: usize = 64;
/// `lastError` after a pairing session ended without approval (declined,
/// timed out or disconnected). The loop stops there; the user retries.
pub const PAIRING_ENDED: &str = "Pairing did not finish. Try pairing again.";
/// How long a paired session waits for `server_info` after its `hello`. A
/// Host that no longer accepts the device (removed, revoked, or a proof that
/// does not verify) answers nothing, so the RPCs held for `server_info`
/// would otherwise wait forever.
const AUTH_TIMEOUT: Duration = Duration::from_secs(15);
/// What a session ends on when that deadline passes. The Host may only be
/// slow, so the text does not ask for pairing again; the loop retries.
const AUTH_NO_ANSWER: &str = "The desktop did not respond. Retrying.";
/// Sessions in a row that time out like that before the loop stops and asks
/// the user to pair again (`needs_repair`) instead of spinning forever.
const AUTH_TIMEOUTS_BEFORE_REPAIR: u32 = 2;
/// What a call that never reached the Host ends on (`bridge_not_sent`): no
/// link, or the session ended while the call waited for `server_info`. A retry
/// is safe, and the app keeps an operation id it holds for such a call.
const NOT_SENT: &str = "This request did not reach the desktop. You can retry it.";
/// `lastError` once the loop gave up on a paired device after those timeouts.
const AUTH_TIMED_OUT: &str = "The desktop did not accept this device. Pair it again.";
/// `lastError` codes the app has its own sentence for. A `pair_denied` code
/// outside this list is dropped and the Host's text is shown as it is.
const KNOWN_ERROR_CODES: [&str; 10] = [
    "pairing_cooldown",
    "pairing_busy",
    "pairing_replaced",
    "pairing_timeout",
    "pairing_declined",
    "pairing_ended",
    "pairing_invalid",
    "pairing_store_failed",
    "auth_timeout",
    "unauthorized",
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeClientStatus {
    pub connected: bool,
    pub paired: bool,
    pub server_id: Option<String>,
    pub host_name: Option<String>,
    pub relay_endpoint: Option<String>,
    pub vault_name: Option<String>,
    pub last_error: Option<String>,
    /// Stable code of `last_error` when it has one (`pairing_declined`,
    /// `unauthorized`, ...), so the app can show its own sentence.
    pub last_error_code: Option<String>,
    /// True once the loop stopped because the desktop no longer accepts this
    /// paired device: it refused its hello, or did not authenticate it twice
    /// in a row. The app asks the user to pair again; the stored pairing is
    /// kept until they do.
    pub needs_repair: bool,
}

impl BridgeClientStatus {
    fn disconnected() -> Self {
        Self {
            connected: false,
            paired: false,
            server_id: None,
            host_name: None,
            relay_endpoint: None,
            vault_name: None,
            last_error: None,
            last_error_code: None,
            needs_repair: false,
        }
    }
}

pub struct BridgeClientController {
    events: broadcast::Sender<BridgeClientEvent>,
    runtime: Mutex<Option<ClientRuntime>>,
    /// Serializes `connect`, `resume` and `disconnect` (see `lock_ops`).
    ops: Mutex<()>,
    /// Held for every client-profile write, by the controller and by the
    /// loops (see `LoopProfile`).
    profile_lock: Arc<Mutex<()>>,
    identity_store: BridgeClientIdentityStore,
    profile_store: BridgeClientProfileStore,
    /// Tests only: makes `save_profile` fail, as a full disk would.
    #[cfg(test)]
    fail_saves: std::sync::atomic::AtomicBool,
    /// Tests only: called at each `PausePoint` (see `pause_at`).
    #[cfg(test)]
    pause: Mutex<Option<PauseHook>>,
}

/// Tests only: a callback that can hold `connect` or `resume` at a point.
#[cfg(test)]
type PauseHook = Arc<dyn Fn(PausePoint) + Send + Sync>;

/// Tests only: where `connect` and `resume` can be held, so a test can run
/// another call in between.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PausePoint {
    /// `connect` saved the new profile and has not started its loop yet.
    ConnectSaved,
    /// `resume` read the stored profile and has not stopped the running loop.
    ResumeLoaded,
}

struct ClientRuntime {
    status: Arc<Mutex<BridgeClientStatus>>,
    commands: mpsc::Sender<ClientCommand>,
    stop: watch::Sender<bool>,
}

struct ClientConnection {
    offer: BridgeOffer,
    identity: BridgeClientIdentity,
    device_name: String,
    profile_store: LoopProfile,
    /// `AUTH_TIMEOUT`; tests shorten it.
    auth_timeout: Duration,
}

/// The client profile as a connection loop sees it. Its writes take the
/// controller's profile lock and are skipped once the loop was told to stop:
/// a loop being replaced must not write over the next computer's profile.
/// `connect` stops the old loop first and then saves under the same lock, so
/// a write either finished before that save or sees the stop and does nothing.
struct LoopProfile {
    store: BridgeClientProfileStore,
    lock: Arc<Mutex<()>>,
    stop: watch::Receiver<bool>,
}

impl LoopProfile {
    fn load(&self) -> Result<Option<BridgeClientProfile>, AppError> {
        self.store.load()
    }

    fn write(
        &self,
        apply: impl FnOnce(&BridgeClientProfileStore) -> Result<(), AppError>,
    ) -> Result<(), AppError> {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        if *self.stop.borrow() {
            return Ok(());
        }
        apply(&self.store)
    }

    fn mark_paired(&self) -> Result<(), AppError> {
        self.write(BridgeClientProfileStore::mark_paired)
    }

    fn save_host_endpoint(&self, endpoint_id: String, relay_url: String) -> Result<(), AppError> {
        self.write(|store| store.save_host_endpoint(endpoint_id, relay_url))
    }
}

#[derive(Debug, Clone)]
pub enum BridgeClientEvent {
    Status(BridgeClientStatus),
    PairPending {
        request_id: String,
        verification_code: String,
    },
    Progress(String),
    Path {
        path: PathKind,
        rtt_ms: Option<f64>,
        probes: Vec<PathProbe>,
    },
    AgentEvent {
        name: String,
        payload: Value,
    },
}

enum ClientCommand {
    Rpc {
        id: String,
        method: String,
        params: Value,
        response: RpcResponse,
    },
}

impl BridgeClientController {
    pub fn new(storage_dir: PathBuf, events: broadcast::Sender<BridgeClientEvent>) -> Self {
        Self {
            events,
            runtime: Mutex::new(None),
            ops: Mutex::new(()),
            profile_lock: Arc::new(Mutex::new(())),
            identity_store: BridgeClientIdentityStore::at_path(storage_dir.clone()),
            profile_store: BridgeClientProfileStore::at_path(storage_dir),
            #[cfg(test)]
            fail_saves: std::sync::atomic::AtomicBool::new(false),
            #[cfg(test)]
            pause: Mutex::new(None),
        }
    }

    /// Pairs with the computer in `offer_url`.
    ///
    /// The order matters: the offer is checked first, so a bad code leaves the
    /// stored pairing and the running link alone; the old loop is stopped
    /// before the new profile is saved, so it cannot write over it (see
    /// `LoopProfile`); only then does the new loop start. A failure after the
    /// old loop stopped falls back to the stored profile (see
    /// `recover_locked`) and still returns its own error.
    pub fn connect(
        &self,
        offer_url: String,
        device_name: String,
    ) -> Result<BridgeClientStatus, AppError> {
        let _ops = self.lock_ops();
        let device_name = device_name.trim().to_string();
        if device_name.is_empty() {
            return Err(AppError::message("device name is required"));
        }
        let offer = BridgeOffer::from_pair_url(&offer_url)?;
        let identity = self.identity_store.load_or_create()?;
        let profile = BridgeClientProfile {
            offer_url,
            device_name,
            paired: false,
            host_endpoint_id: None,
            host_iroh_relay_url: None,
        };
        self.stop_runtime_locked()?;
        if let Err(error) = self.save_profile(&profile) {
            self.recover_locked(&error);
            return Err(error);
        }
        #[cfg(test)]
        self.pause_at(PausePoint::ConnectSaved);
        match self.start_runtime_locked(offer, identity, profile) {
            Ok(status) => Ok(status),
            Err(error) => {
                self.recover_locked(&error);
                Err(error)
            }
        }
    }

    /// After `connect` stopped the old loop and then failed (saving the new
    /// profile, or starting its loop): runs what the stored profile says,
    /// since that is also what the next launch resumes. A paired computer is
    /// started again; its loop then reports as usual. Otherwise (nothing
    /// paired, or that restart failed too) the link stays down and a
    /// disconnected status goes out: a stopped loop sends none, so the
    /// frontend would keep showing the old link as it was. That status names
    /// no computer, so the frontend's filter for late events of another
    /// computer lets it through; `paired` is what the disk says, so a stored
    /// pairing is resumed on the next foreground check or launch.
    ///
    /// `connect` still returns `cause`; a recovery that fails too is only
    /// logged, next to it.
    fn recover_locked(&self, cause: &AppError) {
        let stored = match self.profile_store.load() {
            Ok(stored) => stored,
            Err(error) => {
                log::warn!(
                    target: "agentero::bridge",
                    "pairing failed ({cause}); reading the stored pairing failed too: {error}"
                );
                None
            }
        };
        let paired = stored.as_ref().is_some_and(|profile| profile.paired);
        let restarted = match stored {
            Some(profile) if profile.paired => match self.restart_locked(profile) {
                Ok(status) => Some(status),
                Err(error) => {
                    log::warn!(
                        target: "agentero::bridge",
                        "pairing failed ({cause}); restarting the stored computer failed too: {error}"
                    );
                    None
                }
            },
            _ => None,
        };
        let status = restarted.unwrap_or(BridgeClientStatus {
            paired,
            ..BridgeClientStatus::disconnected()
        });
        let _ = self.events.send(BridgeClientEvent::Status(status));
    }

    /// Starts the loop for a stored, paired profile. The caller holds `ops`
    /// and nothing runs.
    fn restart_locked(&self, profile: BridgeClientProfile) -> Result<BridgeClientStatus, AppError> {
        let offer = BridgeOffer::from_pair_url(&profile.offer_url)?;
        let identity = self.identity_store.load_or_create()?;
        self.start_runtime_locked(offer, identity, profile)
    }

    /// Restarts the link to the stored, paired computer.
    ///
    /// It restarts even a loop that already runs for that same computer: the
    /// app calls this at launch and when it returns to the foreground while
    /// not connected, and a waiting loop would otherwise sit out its retry
    /// delay first.
    pub fn resume(&self) -> Result<BridgeClientStatus, AppError> {
        let _ops = self.lock_ops();
        let Some(profile) = self.profile_store.load()? else {
            return Ok(BridgeClientStatus::disconnected());
        };
        if !profile.paired {
            return Ok(BridgeClientStatus::disconnected());
        }
        let offer = BridgeOffer::from_pair_url(&profile.offer_url)?;
        let identity = self.identity_store.load_or_create()?;
        #[cfg(test)]
        self.pause_at(PausePoint::ResumeLoaded);
        self.stop_runtime_locked()?;
        self.start_runtime_locked(offer, identity, profile)
    }

    pub fn disconnect(&self) -> Result<(), AppError> {
        let _ops = self.lock_ops();
        self.stop_runtime_locked()
    }

    /// Serializes `connect`, `resume` and `disconnect`; each holds it until it
    /// returns. Tauri runs these commands on a thread pool: without it a resume
    /// that read the old profile could restart the old computer over a new
    /// connect, and two connects could end with one computer running and the
    /// other one saved. All three are synchronous, so this std mutex never
    /// crosses an await. It guards no data: a poisoned lock is still taken.
    fn lock_ops(&self) -> MutexGuard<'_, ()> {
        self.ops.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tests only: runs the pause hook, if any. The hook is cloned out first,
    /// so a second call reaching a point is never held up by the hook's lock.
    #[cfg(test)]
    fn pause_at(&self, point: PausePoint) {
        let hook = self
            .pause
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(hook) = hook {
            hook(point);
        }
    }

    /// Saves the client profile under the lock the loops write with.
    fn save_profile(&self, profile: &BridgeClientProfile) -> Result<(), AppError> {
        let _guard = self
            .profile_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        #[cfg(test)]
        if self.fail_saves.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(AppError::message(tests::SAVE_FAILURE));
        }
        self.profile_store.save(profile)
    }

    /// Stops the running loop, if any. The caller holds `ops`.
    fn stop_runtime_locked(&self) -> Result<(), AppError> {
        let runtime = self
            .runtime
            .lock()
            .map_err(|_| AppError::message("Bridge client lock poisoned"))?
            .take();
        if let Some(runtime) = runtime {
            let _ = runtime.stop.send(true);
        }
        Ok(())
    }

    /// Starts the loop for `offer`. The caller holds `ops` and has stopped the
    /// previous loop.
    fn start_runtime_locked(
        &self,
        offer: BridgeOffer,
        identity: BridgeClientIdentity,
        profile: BridgeClientProfile,
    ) -> Result<BridgeClientStatus, AppError> {
        let status = Arc::new(Mutex::new(BridgeClientStatus {
            connected: false,
            paired: profile.paired,
            server_id: Some(offer.server_id.clone()),
            host_name: Some(offer.host_name.clone()),
            relay_endpoint: Some(offer.relay.endpoint.clone()),
            vault_name: None,
            last_error: None,
            last_error_code: None,
            needs_repair: false,
        }));
        let (command_tx, command_rx) = mpsc::channel(64);
        let (stop, stop_rx) = watch::channel(false);
        *self
            .runtime
            .lock()
            .map_err(|_| AppError::message("Bridge client lock poisoned"))? = Some(ClientRuntime {
            status: Arc::clone(&status),
            commands: command_tx,
            stop,
        });
        tokio::spawn(run_client_loop(
            self.events.clone(),
            ClientConnection {
                offer,
                identity,
                device_name: profile.device_name,
                auth_timeout: AUTH_TIMEOUT,
                profile_store: LoopProfile {
                    store: self.profile_store.clone(),
                    lock: Arc::clone(&self.profile_lock),
                    stop: stop_rx.clone(),
                },
            },
            Arc::clone(&status),
            command_rx,
            stop_rx,
        ));
        status_snapshot(&status)
    }

    pub fn status(&self) -> Result<BridgeClientStatus, AppError> {
        let guard = self
            .runtime
            .lock()
            .map_err(|_| AppError::message("Bridge client lock poisoned"))?;
        guard
            .as_ref()
            .map(|runtime| status_snapshot(&runtime.status))
            .transpose()?
            .map_or_else(|| Ok(BridgeClientStatus::disconnected()), Ok)
    }

    pub async fn rpc(&self, method: String, params: Value) -> Result<Value, RpcError> {
        let commands = self
            .runtime
            .lock()
            .map_err(|_| AppError::message("Bridge client lock poisoned"))?
            .as_ref()
            .map(|runtime| runtime.commands.clone())
            .ok_or_else(|| AppError::domain("bridge_not_sent", "No desktop connection"))?;
        let (sender, receiver) = oneshot::channel();
        commands
            .send(ClientCommand::Rpc {
                id: format!("req_{}", uuid::Uuid::new_v4().simple()),
                method,
                params,
                response: sender,
            })
            .await
            .map_err(|_| AppError::domain("bridge_not_sent", "Bridge connection is offline"))?;
        receiver
            .await
            // The loop dropped the request without an answer: the link ended,
            // or the loop stopped or panicked. It may have reached the Host,
            // so its outcome is unknown, like a request lost with the link.
            // This also covers a request still waiting in the command channel
            // that was never sent: the loop cannot tell the two apart, so it
            // errs on the safe side and a retry sends the same operation id.
            .map_err(|_| {
                RpcError::from(AppError::domain(
                    "bridge_outcome_unknown",
                    "Bridge request was cancelled",
                ))
            })?
    }
}

async fn run_client_loop(
    events: broadcast::Sender<BridgeClientEvent>,
    connection: ClientConnection,
    status: Arc<Mutex<BridgeClientStatus>>,
    mut commands: mpsc::Receiver<ClientCommand>,
    mut stop: watch::Receiver<bool>,
) {
    let ClientConnection {
        offer,
        identity,
        device_name,
        profile_store,
        auth_timeout,
    } = connection;
    let endpoint = match RelayEndpoint::parse(&offer.relay.endpoint) {
        Ok(endpoint) => endpoint,
        Err(error) => {
            set_error(&events, &status, error.to_string());
            return;
        }
    };
    // Relay sessions in a row that the Host did not authenticate in time.
    let mut auth_timeouts = AuthTimeouts::default();
    loop {
        if *stop.borrow() {
            return;
        }
        let url = match endpoint.connection_url(&offer.server_id, "client", None) {
            Ok(url) => url,
            Err(error) => {
                set_error(&events, &status, error.to_string());
                return;
            }
        };
        emit_progress(&events, "relayConnecting");
        let result = match tokio::select! {
            result = connect_relay(url, None) => result,
            _ = stop.changed() => return,
        } {
            Ok(mut socket) => {
                emit_progress(&events, "e2eeHandshake");
                run_client_session(
                    &events,
                    &mut socket,
                    &offer,
                    &identity,
                    &device_name,
                    &status,
                    &profile_store,
                    &mut commands,
                    &mut stop,
                    auth_timeout,
                )
                .await
            }
            Err(error) => Err(error),
        };
        if *stop.borrow() {
            return;
        }
        // A session that never got paired is not retried: every retry would
        // put one more request in front of the desktop user. The loop stops on
        // `lastError` until the user pairs again. Paired sessions reconnect.
        if let Some(reason) = unpaired_session_end(&status, result.as_ref().err()) {
            set_failure(&events, &status, &reason);
            return;
        }
        // A paired device the Host refused (removed or revoked), or that it did
        // not authenticate in time twice in a row, needs pairing again:
        // reconnecting would only spin. The loop stops on `needs_repair`. One
        // timeout alone may be a slow Host, so that one is retried.
        let ended = result.as_ref().err().and_then(domain_code);
        if auth_timeouts.relay_session_ended(ended) {
            let reason = match &result {
                Err(error) if ended == Some("unauthorized") => error.to_string(),
                _ => AUTH_TIMED_OUT.to_string(),
            };
            set_needs_repair(&events, &status, reason);
            return;
        }
        match result {
            Ok(()) => set_connected(&events, &status, false),
            Err(error) => set_failure(&events, &status, &error),
        }
        let link = tokio::select! {
            link = try_offline_connection(&offer, &profile_store, &identity) => link,
            _ = stop.changed() => return,
        };
        if let Some(link) = link {
            // The Host signed this device in over the LAN: it still knows it,
            // so an earlier Relay timeout no longer counts toward a repair.
            auth_timeouts.authenticated();
            emit_progress(&events, "offlineLanConnected");
            if let Err(error) = run_offline_client_session(
                &events,
                link,
                &status,
                &profile_store,
                &mut commands,
                &mut stop,
            )
            .await
            {
                set_error(&events, &status, error.to_string());
            }
        }
        // A link stopped while its offline session ran (the user switched to
        // another computer) must not announce one more disconnect: that status
        // still names the old computer and would overwrite the new one's.
        if !set_disconnected_unless_stopped(&events, &status, &stop) {
            return;
        }
        tokio::select! {
            _ = tokio::time::sleep(RECONNECT_DELAY) => {}
            changed = stop.changed() => if changed.is_err() || *stop.borrow() { return; },
        }
    }
}

/// Counts Relay sessions in a row that ended because the Host did not sign
/// the device in within `AUTH_TIMEOUT`.
#[derive(Debug, Default)]
struct AuthTimeouts(u32);

impl AuthTimeouts {
    /// Records how a paired Relay session ended (its error code, if any).
    /// True when the device needs pairing again: the Host refused it, or did
    /// not sign it in `AUTH_TIMEOUTS_BEFORE_REPAIR` times in a row.
    fn relay_session_ended(&mut self, code: Option<&str>) -> bool {
        self.0 = if code == Some("auth_timeout") {
            self.0 + 1
        } else {
            0
        };
        code == Some("unauthorized") || self.0 >= AUTH_TIMEOUTS_BEFORE_REPAIR
    }

    /// The Host signed the device in another way (the offline LAN link).
    fn authenticated(&mut self) {
        self.0 = 0;
    }
}

/// The error an unpaired session ends on, or None for a paired one (which
/// reconnects). A `pair_denied` reason the Host already sent wins over the
/// generic text, so the user sees why, and it keeps its code.
fn unpaired_session_end(
    status: &Arc<Mutex<BridgeClientStatus>>,
    error: Option<&AppError>,
) -> Option<AppError> {
    let current = status_snapshot(status).ok()?;
    if current.paired {
        return None;
    }
    // A refusal the Host already sent wins over how the link then ended: the
    // Host closes right after it, and an abrupt close must not replace why.
    let refused = current
        .last_error_code
        .as_deref()
        .is_some_and(|code| code.starts_with("pairing_"));
    Some(match (error, current.last_error) {
        (_, Some(text)) if refused => with_known_code(current.last_error_code.as_deref(), text),
        (Some(error), _) => with_known_code(domain_code(error), error.to_string()),
        (None, Some(text)) => with_known_code(current.last_error_code.as_deref(), text),
        (None, None) => AppError::domain("pairing_ended", PAIRING_ENDED),
    })
}

/// The wire code of a domain error, if it is one.
fn domain_code(error: &AppError) -> Option<&'static str> {
    match error {
        AppError::Domain { code, .. } => Some(*code),
        _ => None,
    }
}

/// `text` as a domain error when `code` is one the app knows, else plain.
fn with_known_code(code: Option<&str>, text: String) -> AppError {
    match code.and_then(|wire| KNOWN_ERROR_CODES.into_iter().find(|known| *known == wire)) {
        Some(code) => AppError::domain(code, text),
        None => AppError::message(text),
    }
}

async fn try_offline_connection(
    offer: &BridgeOffer,
    profile_store: &LoopProfile,
    identity: &BridgeClientIdentity,
) -> Option<super::direct::AuthenticatedDirectLink> {
    let profile = profile_store.load().ok().flatten()?;
    if !profile.paired
        || BridgeOffer::from_pair_url(&profile.offer_url).ok().as_ref() != Some(offer)
    {
        return None;
    }
    let host_endpoint_id = profile.host_endpoint_id.as_deref()?.parse().ok()?;
    match tokio::time::timeout(
        super::direct::OFFLINE_CONNECT_DEADLINE,
        super::direct::connect_offline(host_endpoint_id, &offer.host_public_key_b64, identity),
    )
    .await
    {
        Ok(Ok(link)) => Some(link),
        Ok(Err(error)) => {
            log::debug!(target: "agentero::bridge", "offline LAN connection unavailable: {error}");
            None
        }
        Err(_) => None,
    }
}

async fn run_offline_client_session(
    events: &broadcast::Sender<BridgeClientEvent>,
    authenticated: super::direct::AuthenticatedDirectLink,
    status: &Arc<Mutex<BridgeClientStatus>>,
    profile_store: &LoopProfile,
    commands: &mut mpsc::Receiver<ClientCommand>,
    stop: &mut watch::Receiver<bool>,
) -> Result<(), AppError> {
    set_connected(events, status, true);
    emit_path(
        events,
        authenticated.link.path,
        Some(authenticated.link.rtt),
        &[],
    );
    let cipher = authenticated.cipher;
    let (mut channel, mut inbox) = authenticated.link.into_channel(Arc::clone(&cipher));
    run_offline_rpcs(
        events,
        &mut channel,
        &cipher,
        &mut inbox,
        status,
        profile_store,
        commands,
        stop,
    )
    .await
}

/// Where the offline session writes its RPCs: the direct channel, or a
/// recorder in tests.
trait OfflineSink {
    async fn send_message(
        &mut self,
        cipher: &SessionCipher,
        message: &BridgeMessage,
    ) -> Result<(), AppError>;
}

impl OfflineSink for super::direct::DirectChannel {
    async fn send_message(
        &mut self,
        cipher: &SessionCipher,
        message: &BridgeMessage,
    ) -> Result<(), AppError> {
        self.send(cipher, message).await
    }
}

/// The offline session's RPC loop. Every way out fails the RPCs still out
/// with `bridge_outcome_unknown`, as the Relay session does: the Host may
/// have run them, so a retry must send the same operation id.
#[allow(clippy::too_many_arguments)]
async fn run_offline_rpcs(
    events: &broadcast::Sender<BridgeClientEvent>,
    sink: &mut impl OfflineSink,
    cipher: &SessionCipher,
    inbox: &mut super::direct::DirectInbox,
    status: &Arc<Mutex<BridgeClientStatus>>,
    profile_store: &LoopProfile,
    commands: &mut mpsc::Receiver<ClientCommand>,
    stop: &mut watch::Receiver<bool>,
) -> Result<(), AppError> {
    let mut pending = HashMap::new();
    let result: Result<(), AppError> = async {
        loop {
            tokio::select! {
                changed = stop.changed() => if changed.is_err() || *stop.borrow() { return Ok(()); },
                command = commands.recv() => {
                    let Some(ClientCommand::Rpc { id, method, params, response }) = command else { return Ok(()); };
                    if !status_snapshot(status)?.paired {
                        let _ = response.send(Err(AppError::domain("unauthorized", "Pair this device before using remote access").into()));
                        continue;
                    }
                    match sink.send_message(cipher, &BridgeMessage::Rpc { id: id.clone(), method, params }).await {
                        Ok(()) => { pending.insert(id, response); }
                        Err(error) => {
                            // The write may have gone out in part: outcome unknown.
                            let _ = response.send(Err(AppError::domain("bridge_outcome_unknown", error.to_string()).into()));
                            return Err(error);
                        }
                    }
                }
                incoming = inbox.recv() => {
                    let Some(message) = incoming else { return Ok(()); };
                    let message = message?;
                    match &message {
                        BridgeMessage::PathUpdate { path, rtt_ms, probes } => {
                            let _ = events.send(BridgeClientEvent::Path { path: *path, rtt_ms: *rtt_ms, probes: probes.clone() });
                        }
                        _ => handle_message(events, status, &mut pending, profile_store, message)?,
                    }
                }
            }
        }
    }
    .await;
    let reason = match &result {
        Ok(()) => "Desktop connection was closed".to_string(),
        Err(error) => error.to_string(),
    };
    fail_pending(&mut pending, &reason);
    result
}

#[allow(clippy::too_many_arguments)]
async fn run_client_session(
    events: &broadcast::Sender<BridgeClientEvent>,
    socket: &mut super::RelaySocket,
    offer: &BridgeOffer,
    identity: &BridgeClientIdentity,
    device_name: &str,
    status: &Arc<Mutex<BridgeClientStatus>>,
    profile_store: &LoopProfile,
    commands: &mut mpsc::Receiver<ClientCommand>,
    stop: &mut watch::Receiver<bool>,
    auth_timeout: Duration,
) -> Result<(), AppError> {
    let host_public = decode_public_key(&offer.host_public_key_b64)?;
    let ephemeral = SecretKey::generate(&mut crypto_box::aead::OsRng);
    send_text(
        socket,
        serde_json::to_string(&E2eeHandshake::hello(ephemeral.public_key().as_bytes()))?,
    )
    .await?;
    let RelayFrame::Text(payload) = next_frame(socket).await? else {
        return Err(AppError::message("Relay closed during E2EE handshake"));
    };
    if serde_json::from_str::<E2eeHandshake>(&payload)? != E2eeHandshake::E2eeReady {
        return Err(AppError::message("Desktop rejected E2EE handshake"));
    }
    let cipher = Arc::new(SessionCipher::from_keys(&ephemeral, &host_public));
    let capabilities = vec![CAPABILITY_DIRECT_V1.to_string()];
    let initial = if status_snapshot(status)?.paired {
        emit_progress(events, "authenticating");
        BridgeMessage::Hello {
            device_id: identity.device_id.clone(),
            protocol_version: 1,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            capabilities,
        }
    } else {
        emit_progress(events, "pairing");
        BridgeMessage::PairRequest {
            request_id: format!("pair_{}", uuid::Uuid::new_v4().simple()),
            device_id: identity.device_id.clone(),
            device_name: device_name.to_string(),
            device_public_key_b64: identity.public_key_b64.clone(),
            capabilities,
        }
    };
    send_encrypted(socket, &cipher, &initial).await?;
    // An older Host answers a paired device it no longer accepts with nothing
    // at all, and a current one a proof it cannot verify, so a hello that
    // `server_info` does not follow in time ends the session.
    let mut auth_deadline = matches!(initial, BridgeMessage::Hello { .. })
        .then(|| tokio::time::Instant::now() + auth_timeout);

    let mut pending = HashMap::new();
    let mut dual = DualPath::new();
    let mut probe_task: Option<ProbeTask> = None;
    let mut retry_at: Option<tokio::time::Instant> = None;
    let mut retry_attempt = 0_u32;
    let mut had_iroh_link = false;
    // False until the Host's `server_info` says this session is authenticated.
    let mut ready = false;
    let mut queued: Vec<(String, String, Value, RpcResponse)> = Vec::new();
    let result: Result<(), AppError> = async {
        loop {
            if had_iroh_link && dual.path() == PathKind::Relay {
                had_iroh_link = false;
                emit_path(events, PathKind::Relay, None, &[]);
                retry_attempt = 0;
                retry_at = Some(tokio::time::Instant::now() + DIRECT_LOST_RETRY);
            }
            let incoming = tokio::select! {
                // In order: a frame that is ready (such as `server_info`) is
                // read before an auth deadline that elapsed in the same poll.
                biased;
                changed = stop.changed() => {
                    if changed.is_err() || *stop.borrow() {
                        return Ok(());
                    }
                    continue;
                }
                command = commands.recv() => {
                    let Some(ClientCommand::Rpc { id, method, params, response }) = command else {
                        return Ok(());
                    };
                    if !status_snapshot(status)?.paired {
                        let _ = response.send(Err(AppError::domain(
                            "unauthorized",
                            "Pair this device before using remote access",
                        ).into()));
                        continue;
                    }
                    // The Host accepts RPCs only after it has checked the
                    // device proof and sent `server_info`; until then they wait
                    // here instead of coming back as "unauthorized".
                    if !ready {
                        if queued.len() >= MAX_QUEUED_RPCS {
                            let _ = response.send(Err(AppError::domain(
                                "requests_busy",
                                "Too many requests are waiting for the desktop",
                            ).into()));
                        } else {
                            queued.push((id, method, params, response));
                        }
                        continue;
                    }
                    match dual
                        .send(socket, &cipher, BridgeMessage::Rpc { id: id.clone(), method, params })
                        .await
                    {
                        Ok(()) => {
                            pending.insert(id, response);
                        }
                        Err(error) => {
                            let _ = response.send(Err(error.into()));
                        }
                    }
                    continue;
                }
                frame = next_frame(socket) => match frame? {
                    RelayFrame::Close => return Ok(()),
                    RelayFrame::Text(_) => continue,
                    RelayFrame::Binary(frame) => {
                        serde_json::from_slice::<BridgeMessage>(&cipher.decrypt(&frame)?)?
                    }
                },
                direct = dual.recv_direct() => match direct {
                    Ok(message) => message,
                    Err(error) => {
                        log::info!(target: "agentero::bridge", "direct path lost ({error}); back on Relay");
                        dual.detach(socket, &cipher).await?;
                        continue;
                    }
                },
                joined = join_probe(&mut probe_task) => {
                    probe_task = None;
                    let Ok((target, link, probes)) = joined else { continue; };
                    let path = link.as_ref().map_or(PathKind::Relay, |link| link.path);
                    send_encrypted(
                        socket,
                        &cipher,
                        &BridgeMessage::DirectResult {
                            session: target.session,
                            path,
                            probes: probes.clone(),
                        },
                    )
                    .await?;
                    match link {
                        Some(link) => {
                            let rtt = link.rtt;
                            let (channel, inbox) = link.into_channel(Arc::clone(&cipher));
                            dual.attach(socket, &cipher, channel, inbox).await?;
                            had_iroh_link = true;
                            retry_attempt = 0;
                            retry_at = None;
                            if dual.path() != PathKind::Relay {
                                log::info!(target: "agentero::bridge", "direct path {path:?} attached (rtt {rtt:?})");
                                emit_path(events, path, Some(rtt), &probes);
                            }
                        }
                        None => {
                            retry_at = Some(tokio::time::Instant::now() + retry_delay(retry_attempt));
                            retry_attempt = retry_attempt.saturating_add(1);
                            emit_path(events, PathKind::Relay, None, &probes);
                        }
                    }
                    continue;
                }
                _ = sleep_until_opt(auth_deadline) => {
                    if ready {
                        auth_deadline = None;
                        continue;
                    }
                    log::warn!(target: "agentero::bridge", "the desktop did not authenticate this device within {auth_timeout:?}");
                    // The RPCs held for `server_info` never reached the Host;
                    // the end of the session fails them with this code.
                    return Err(AppError::domain("auth_timeout", AUTH_NO_ANSWER));
                }
                _ = sleep_until_opt(retry_at) => {
                    retry_at = None;
                    if dual.sequenced && dual.path() == PathKind::Relay && probe_task.is_none() {
                        send_encrypted(socket, &cipher, &BridgeMessage::DirectRetry { reason: "retry".to_string() }).await?;
                    }
                    continue;
                }
            };

            let (messages, ack) = dual.on_incoming(incoming);
            if ack {
                dual.send_ack(socket, &cipher).await?;
            }
            for message in messages {
                match message {
                    BridgeMessage::DeviceChallenge { nonce_b64 } => {
                        let nonce = URL_SAFE_NO_PAD.decode(nonce_b64).map_err(|_| {
                            AppError::message("Bridge challenge is not valid base64url")
                        })?;
                        send_encrypted(
                            socket,
                            &cipher,
                            &BridgeMessage::DeviceProof {
                                signature_b64: identity.sign_challenge(&nonce)?,
                            },
                        )
                        .await?;
                    }
                    BridgeMessage::DirectOffer {
                        session,
                        endpoint_id,
                        token,
                        relay_url,
                        relay_token,
                        candidates,
                    } => {
                        let Ok(endpoint_id) = endpoint_id.parse::<super::direct::EndpointId>() else {
                            log::warn!(target: "agentero::bridge", "direct offer has an invalid endpoint id");
                            continue;
                        };
                        if let Some(task) = probe_task.take() {
                            task.abort();
                        }
                        retry_at = None;
                        // No progress phase here: a probe ends in `bridge:path`.
                        // Without a relay the local network and public IPv6 are left.
                        let relay = match (!relay_url.is_empty())
                            .then(|| relay_config(&relay_url, relay_token.as_ref()))
                            .transpose()
                        {
                            Ok(relay) => relay,
                            Err(error) => {
                                log::warn!(target: "agentero::bridge", "direct offer refused: {error}");
                                continue;
                            }
                        };
                        if status_snapshot(status)?.paired && !*stop.borrow() {
                            if let Err(error) = profile_store.save_host_endpoint(
                                endpoint_id.to_string(), relay_url,
                            ) {
                                log::warn!(target: "agentero::bridge", "could not save paired Host endpoint: {error}");
                            }
                        }
                        probe_task = Some(tokio::spawn(probe_offer(
                            OfferTarget { session, endpoint_id, token: token.0, relay },
                            candidates,
                            Arc::clone(&cipher),
                        )));
                    }
                    other => {
                        // A Host refuses a paired device it does not know (or
                        // revoked) with `pair_denied` + `unauthorized` and
                        // closes: the session ends there, without the timer.
                        if let BridgeMessage::PairDenied { code: Some(code), reason, .. } = &other {
                            if code == "unauthorized" && !ready {
                                return Err(AppError::domain("unauthorized", reason.clone()));
                            }
                        }
                        let server_info = matches!(other, BridgeMessage::ServerInfo { .. });
                        if let BridgeMessage::ServerInfo { capabilities, .. } = &other {
                            dual.sequenced = capabilities.iter().any(|c| c == CAPABILITY_DIRECT_V1);
                            emit_progress(events, "connected");
                            emit_path(events, PathKind::Relay, None, &[]);
                        }
                        handle_message(events, status, &mut pending, profile_store, other)?;
                        if server_info && !ready {
                            ready = true;
                            auth_deadline = None;
                            for (id, method, params, response) in queued.drain(..) {
                                match dual
                                    .send(socket, &cipher, BridgeMessage::Rpc { id: id.clone(), method, params })
                                    .await
                                {
                                    Ok(()) => {
                                        pending.insert(id, response);
                                    }
                                    Err(error) => {
                                        let _ = response.send(Err(error.into()));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    .await;

    dual.close();
    if let Some(task) = probe_task.take() {
        task.abort();
    }
    let reason = match &result {
        Ok(()) => "Desktop connection was closed".to_string(),
        Err(error) => error.to_string(),
    };
    fail_pending(&mut pending, &reason);
    // RPCs still held for `server_info` never reached the Host, however the
    // session ended: they say so, and a retry is safe. How the session itself
    // ended (`auth_timeout`, `unauthorized`) goes to the status, not to them:
    // they are not retried on their own, and the app asks for pairing from
    // `needs_repair` alone.
    for (_, _, _, response) in queued.drain(..) {
        let _ = response.send(Err(AppError::domain("bridge_not_sent", NOT_SENT).into()));
    }
    result
}

/// Delay before asking for a fresh offer after a working direct path drops.
const DIRECT_LOST_RETRY: Duration = Duration::from_secs(1);

type ProbeTask = tokio::task::JoinHandle<(OfferTarget, Option<DirectLink>, Vec<PathProbe>)>;

async fn join_probe(
    task: &mut Option<ProbeTask>,
) -> Result<(OfferTarget, Option<DirectLink>, Vec<PathProbe>), tokio::task::JoinError> {
    match task.as_mut() {
        Some(task) => task.await,
        None => std::future::pending().await,
    }
}

async fn sleep_until_opt(at: Option<tokio::time::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// `bridge:path` — which path carries traffic now, with the probe report.
fn emit_path(
    events: &broadcast::Sender<BridgeClientEvent>,
    path: PathKind,
    rtt: Option<Duration>,
    probes: &[PathProbe],
) {
    let _ = events.send(BridgeClientEvent::Path {
        path,
        rtt_ms: rtt.map(|rtt| rtt.as_secs_f64() * 1000.0),
        probes: probes.to_vec(),
    });
}

type RpcResponse = oneshot::Sender<Result<Value, RpcError>>;

fn handle_message(
    events: &broadcast::Sender<BridgeClientEvent>,
    status: &Arc<Mutex<BridgeClientStatus>>,
    pending: &mut HashMap<String, RpcResponse>,
    profile_store: &LoopProfile,
    message: BridgeMessage,
) -> Result<(), AppError> {
    match message {
        BridgeMessage::PairPending {
            request_id,
            verification_code,
        } => {
            let _ = events.send(BridgeClientEvent::PairPending {
                request_id,
                verification_code,
            });
        }
        BridgeMessage::PairOk { .. } => {
            profile_store.mark_paired()?;
            let mut current = status
                .lock()
                .map_err(|_| AppError::message("Bridge client status lock poisoned"))?;
            current.paired = true;
            current.last_error = None;
            current.last_error_code = None;
            current.needs_repair = false;
            let _ = events.send(BridgeClientEvent::Status(current.clone()));
        }
        BridgeMessage::PairDenied { reason, code, .. } => {
            set_failure(events, status, &with_known_code(code.as_deref(), reason));
        }
        BridgeMessage::ServerInfo { vault_name, .. } => {
            let mut current = status
                .lock()
                .map_err(|_| AppError::message("Bridge client status lock poisoned"))?;
            current.vault_name = vault_name;
            current.connected = true;
            current.last_error = None;
            current.last_error_code = None;
            current.needs_repair = false;
            let _ = events.send(BridgeClientEvent::Status(current.clone()));
        }
        BridgeMessage::RpcResult {
            id,
            ok,
            data,
            error,
        } => {
            if let Some(sender) = pending.remove(&id) {
                let result = if ok {
                    Ok(data.unwrap_or(Value::Null))
                } else {
                    Err(error.unwrap_or_else(|| AppError::message("Bridge RPC failed").into()))
                };
                let _ = sender.send(result);
            }
        }
        BridgeMessage::Event { name, payload } => {
            let _ = events.send(BridgeClientEvent::AgentEvent { name, payload });
        }
        BridgeMessage::PathUpdate {
            path,
            rtt_ms,
            probes,
        } => {
            let _ = events.send(BridgeClientEvent::Path {
                path,
                rtt_ms,
                probes,
            });
        }
        _ => {}
    }
    Ok(())
}

async fn send_encrypted(
    socket: &mut super::RelaySocket,
    cipher: &SessionCipher,
    message: &BridgeMessage,
) -> Result<(), AppError> {
    send_binary(socket, cipher.encrypt(&serde_json::to_vec(message)?)?).await
}

fn decode_public_key(value: &str) -> Result<PublicKey, AppError> {
    let bytes: [u8; 32] = URL_SAFE_NO_PAD
        .decode(value)
        .map_err(|_| AppError::message("E2EE public key is not valid base64url"))?
        .try_into()
        .map_err(|_| AppError::message("E2EE public key must contain 32 bytes"))?;
    Ok(PublicKey::from(bytes))
}

fn status_snapshot(
    status: &Arc<Mutex<BridgeClientStatus>>,
) -> Result<BridgeClientStatus, AppError> {
    status
        .lock()
        .map(|status| status.clone())
        .map_err(|_| AppError::message("Bridge client status lock poisoned"))
}

fn set_connected(
    events: &broadcast::Sender<BridgeClientEvent>,
    status: &Arc<Mutex<BridgeClientStatus>>,
    connected: bool,
) {
    if let Ok(mut current) = status.lock() {
        current.connected = connected;
        if connected {
            current.last_error = None;
            current.last_error_code = None;
        }
        let _ = events.send(BridgeClientEvent::Status(current.clone()));
    }
}

/// `set_connected(false)`, unless the loop was told to stop. Returns false
/// (and sends nothing) when it was.
fn set_disconnected_unless_stopped(
    events: &broadcast::Sender<BridgeClientEvent>,
    status: &Arc<Mutex<BridgeClientStatus>>,
    stop: &watch::Receiver<bool>,
) -> bool {
    if *stop.borrow() {
        return false;
    }
    set_connected(events, status, false);
    true
}

fn emit_progress(events: &broadcast::Sender<BridgeClientEvent>, phase: &str) {
    let _ = events.send(BridgeClientEvent::Progress(phase.to_string()));
}

fn set_error(
    events: &broadcast::Sender<BridgeClientEvent>,
    status: &Arc<Mutex<BridgeClientStatus>>,
    error: String,
) {
    if let Ok(mut current) = status.lock() {
        current.connected = false;
        current.last_error = Some(error);
        current.last_error_code = None;
        let _ = events.send(BridgeClientEvent::Status(current.clone()));
    }
}

/// `set_error` for an `AppError`, keeping a domain error's code so the app
/// can show its own sentence.
fn set_failure(
    events: &broadcast::Sender<BridgeClientEvent>,
    status: &Arc<Mutex<BridgeClientStatus>>,
    error: &AppError,
) {
    if let Ok(mut current) = status.lock() {
        current.connected = false;
        current.last_error = Some(error.to_string());
        current.last_error_code = domain_code(error).map(str::to_string);
        let _ = events.send(BridgeClientEvent::Status(current.clone()));
    }
}

/// The loop gave up on a paired device the desktop no longer accepts: the
/// app asks the user to pair again (see `BridgeClientStatus::needs_repair`).
fn set_needs_repair(
    events: &broadcast::Sender<BridgeClientEvent>,
    status: &Arc<Mutex<BridgeClientStatus>>,
    reason: String,
) {
    if let Ok(mut current) = status.lock() {
        current.connected = false;
        current.needs_repair = true;
        current.last_error = Some(reason);
        current.last_error_code = Some("unauthorized".to_string());
        let _ = events.send(BridgeClientEvent::Status(current.clone()));
    }
}

/// Fails the RPCs already sent when the link drops. The Host may have run
/// them, so the code tells the caller the outcome is unknown.
fn fail_pending(pending: &mut HashMap<String, RpcResponse>, message: &str) {
    for (_, sender) in pending.drain() {
        let _ = sender.send(Err(
            AppError::domain("bridge_outcome_unknown", message).into()
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connected_to(server_id: &str) -> Arc<Mutex<BridgeClientStatus>> {
        Arc::new(Mutex::new(BridgeClientStatus {
            connected: true,
            paired: true,
            server_id: Some(server_id.into()),
            ..BridgeClientStatus::disconnected()
        }))
    }

    #[test]
    fn a_stopped_link_sends_no_last_status() {
        let (events, mut received) = broadcast::channel(8);
        let status = connected_to("desk-a");
        let (stop_tx, stop) = watch::channel(false);
        stop_tx.send(true).unwrap();

        assert!(!set_disconnected_unless_stopped(&events, &status, &stop));
        // Nothing names the old computer after the switch.
        assert!(received.try_recv().is_err());
        assert!(status.lock().unwrap().connected);
    }

    #[test]
    fn a_running_link_still_reports_its_disconnect() {
        let (events, mut received) = broadcast::channel(8);
        let status = connected_to("desk-a");
        let (_stop_tx, stop) = watch::channel(false);

        assert!(set_disconnected_unless_stopped(&events, &status, &stop));
        match received.try_recv() {
            Ok(BridgeClientEvent::Status(next)) => {
                assert!(!next.connected);
                assert_eq!(next.server_id.as_deref(), Some("desk-a"));
            }
            _ => panic!("expected one status event"),
        }
    }

    const DESK_A: &str = "agt_desk_a0001";
    const DESK_B: &str = "agt_desk_b0001";
    const DESK_C: &str = "agt_desk_c0001";

    fn offer_url(server_id: &str) -> String {
        BridgeOffer {
            v: 1,
            server_id: server_id.to_string(),
            host_public_key_b64: URL_SAFE_NO_PAD.encode([7u8; 32]),
            relay: crate::protocol::RelayOffer {
                endpoint: "ws://127.0.0.1:9".to_string(),
            },
            host_name: "Desk".to_string(),
            pin: false,
        }
        .to_pair_url()
        .expect("pair URL")
        .to_string()
    }

    fn profile_for(server_id: &str, paired: bool) -> BridgeClientProfile {
        BridgeClientProfile {
            offer_url: offer_url(server_id),
            device_name: "Phone".to_string(),
            paired,
            host_endpoint_id: None,
            host_iroh_relay_url: None,
        }
    }

    fn test_dir() -> PathBuf {
        std::env::temp_dir().join(format!(
            "agentero-bridge-client-test-{}",
            uuid::Uuid::new_v4()
        ))
    }

    type Call<'a> = Box<dyn FnOnce(&BridgeClientController) + Send + 'a>;

    struct Fixture {
        controller: BridgeClientController,
        // Never driven: the loops are spawned but never polled, so nothing
        // reaches the network.
        runtime: tokio::runtime::Runtime,
        dir: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = test_dir();
            let (events, _) = broadcast::channel(64);
            Self {
                controller: BridgeClientController::new(dir.clone(), events),
                runtime: tokio::runtime::Builder::new_current_thread()
                    .build()
                    .expect("runtime"),
                dir,
            }
        }

        /// Holds `first` at `point`, runs `second` meanwhile, then lets
        /// `first` go on. Each call runs on its own thread, as the Tauri
        /// thread pool runs overlapping commands. With the ops lock `second`
        /// waits for `first`, so it gets a short while before `first` is let
        /// go; without the lock it runs to the end in between.
        fn interleave(&self, point: PausePoint, first: Call<'_>, second: Call<'_>) {
            let (paused_tx, paused_rx) = std::sync::mpsc::channel::<()>();
            let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
            let hook_state = Arc::new((
                std::sync::atomic::AtomicBool::new(true),
                Mutex::new(paused_tx),
                Mutex::new(release_rx),
            ));
            let state = Arc::clone(&hook_state);
            let hook: PauseHook = Arc::new(move |at| {
                // Only the first call that reaches the point waits there.
                if at != point || !state.0.swap(false, std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                let _ = state.1.lock().expect("paused sender").send(());
                let _ = state
                    .2
                    .lock()
                    .expect("release receiver")
                    .recv_timeout(Duration::from_secs(5));
            });
            *self.controller.pause.lock().expect("pause hook") = Some(hook);

            let handle = self.runtime.handle();
            let controller = &self.controller;
            std::thread::scope(|scope| {
                let first = scope.spawn(move || {
                    let _entered = handle.enter();
                    first(controller);
                });
                paused_rx
                    .recv_timeout(Duration::from_secs(5))
                    .expect("the first call reached the pause point");
                let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
                let second = scope.spawn(move || {
                    let _entered = handle.enter();
                    second(controller);
                    let _ = done_tx.send(());
                });
                let _ = done_rx.recv_timeout(Duration::from_millis(500));
                let _ = release_tx.send(());
                first.join().expect("first call");
                second.join().expect("second call");
            });
            *self.controller.pause.lock().expect("pause hook") = None;
        }

        /// The computer the running loop is for.
        fn running(&self) -> Option<String> {
            self.controller.status().expect("status").server_id
        }

        /// The computer in the stored profile, and whether it is paired.
        fn saved(&self) -> Option<(String, bool)> {
            self.controller
                .profile_store
                .load()
                .expect("load profile")
                .map(|profile| {
                    let offer =
                        BridgeOffer::from_pair_url(&profile.offer_url).expect("saved offer");
                    (offer.server_id, profile.paired)
                })
        }

        /// The running loop's identity (its status cell) and its stop flag.
        fn link(&self) -> (usize, bool) {
            let guard = self.controller.runtime.lock().expect("runtime lock");
            let runtime = guard.as_ref().expect("a running link");
            let stopped = *runtime.stop.borrow();
            (Arc::as_ptr(&runtime.status) as usize, stopped)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = self.controller.disconnect();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn concurrent_connects_run_the_computer_they_saved() {
        let fixture = Fixture::new();
        for round in 0..3 {
            // B is saved and its loop not started yet when C's connect comes.
            fixture.interleave(
                PausePoint::ConnectSaved,
                Box::new(|c| {
                    c.connect(offer_url(DESK_B), "Phone".into())
                        .expect("connect B");
                }),
                Box::new(|c| {
                    c.connect(offer_url(DESK_C), "Phone".into())
                        .expect("connect C");
                }),
            );
            // C waited for B, so C is both saved and running.
            assert_eq!(
                fixture.saved(),
                Some((DESK_C.to_string(), false)),
                "round {round}"
            );
            assert_eq!(fixture.running().as_deref(), Some(DESK_C), "round {round}");
        }
    }

    #[test]
    fn a_resume_racing_a_connect_runs_the_computer_saved() {
        let fixture = Fixture::new();
        for round in 0..3 {
            // Paired with A, nothing running yet (the app just launched).
            fixture.controller.disconnect().expect("disconnect");
            fixture
                .controller
                .save_profile(&profile_for(DESK_A, true))
                .expect("store A");
            // The resume has read A and not restarted anything yet when the
            // connect to B comes.
            fixture.interleave(
                PausePoint::ResumeLoaded,
                Box::new(|c| {
                    c.resume().expect("resume");
                }),
                Box::new(|c| {
                    c.connect(offer_url(DESK_B), "Phone".into())
                        .expect("connect B");
                }),
            );
            assert_eq!(
                fixture.saved(),
                Some((DESK_B.to_string(), false)),
                "round {round}"
            );
            assert_eq!(fixture.running().as_deref(), Some(DESK_B), "round {round}");
        }
    }

    #[test]
    fn a_bad_pairing_code_keeps_the_stored_pairing_and_the_link() {
        let fixture = Fixture::new();
        {
            let _entered = fixture.runtime.enter();
            fixture
                .controller
                .connect(offer_url(DESK_A), "Phone".into())
                .expect("connect A");
        }
        let before = fixture.controller.profile_store.load().expect("load");
        assert!(before.is_some());
        let (link_before, stopped) = fixture.link();
        assert!(!stopped);

        for bad in [
            String::new(),
            "https://example.com/pair".to_string(),
            "agentero://pair#offer=not-base64!".to_string(),
            offer_url("desk-without-prefix"),
        ] {
            let _entered = fixture.runtime.enter();
            assert!(
                fixture
                    .controller
                    .connect(bad.clone(), "Phone".into())
                    .is_err(),
                "accepted {bad:?}"
            );
        }

        assert_eq!(
            fixture.controller.profile_store.load().expect("load"),
            before
        );
        let (link_after, stopped) = fixture.link();
        assert_eq!(link_after, link_before, "the running link was replaced");
        assert!(!stopped, "the running link was stopped");
        assert_eq!(fixture.running().as_deref(), Some(DESK_A));
    }

    #[test]
    fn a_stopped_loop_does_not_write_the_profile() {
        let dir = test_dir();
        let store = BridgeClientProfileStore::at_path(dir.clone());
        store.save(&profile_for(DESK_B, false)).expect("store B");
        let (stop_tx, stop) = watch::channel(false);
        let profile = LoopProfile {
            store: store.clone(),
            lock: Arc::new(Mutex::new(())),
            stop,
        };

        // Replaced by another computer: its late writes do nothing.
        stop_tx.send(true).expect("stop");
        profile.mark_paired().expect("mark paired");
        profile
            .save_host_endpoint("endpoint".into(), "https://relay.example".into())
            .expect("save endpoint");
        assert_eq!(
            store.load().expect("load"),
            Some(profile_for(DESK_B, false))
        );

        // A running loop still writes.
        let (_running_tx, running) = watch::channel(false);
        let profile = LoopProfile {
            store: store.clone(),
            lock: Arc::new(Mutex::new(())),
            stop: running,
        };
        profile.mark_paired().expect("mark paired");
        assert!(store.load().expect("load").expect("profile").paired);

        std::fs::remove_dir_all(dir).expect("clean test directory");
    }

    /// The error `save_profile` returns while `fail_saves` is set.
    pub(super) const SAVE_FAILURE: &str = "test: saving the client profile failed";

    /// The next status event, if one was sent.
    fn next_status(
        received: &mut broadcast::Receiver<BridgeClientEvent>,
    ) -> Option<BridgeClientStatus> {
        loop {
            match received.try_recv() {
                Ok(BridgeClientEvent::Status(status)) => return Some(status),
                Ok(_) => continue,
                Err(_) => return None,
            }
        }
    }

    #[test]
    fn a_failed_save_restarts_the_stored_paired_computer() {
        let fixture = Fixture::new();
        let _entered = fixture.runtime.enter();
        fixture
            .controller
            .save_profile(&profile_for(DESK_A, true))
            .expect("store A");
        fixture.controller.resume().expect("resume A");
        assert_eq!(fixture.running().as_deref(), Some(DESK_A));

        let mut received = fixture.controller.events.subscribe();
        fixture
            .controller
            .fail_saves
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let error = fixture
            .controller
            .connect(offer_url(DESK_B), "Phone".into())
            .expect_err("the save fails");
        fixture
            .controller
            .fail_saves
            .store(false, std::sync::atomic::Ordering::SeqCst);

        // The save's own error, not one from the recovery.
        assert_eq!(error.to_string(), SAVE_FAILURE);
        assert_eq!(fixture.running().as_deref(), Some(DESK_A));
        assert_eq!(fixture.saved(), Some((DESK_A.to_string(), true)));
        let (_, stopped) = fixture.link();
        assert!(!stopped, "the restarted link is already stopped");
        let status = next_status(&mut received).expect("a status event");
        assert_eq!(status.server_id.as_deref(), Some(DESK_A));
        assert!(status.paired);
    }

    #[test]
    fn a_failed_save_without_a_pairing_reports_disconnected() {
        let fixture = Fixture::new();
        let _entered = fixture.runtime.enter();
        // Still waiting for A to approve: stored, not paired.
        fixture
            .controller
            .connect(offer_url(DESK_A), "Phone".into())
            .expect("connect A");

        let mut received = fixture.controller.events.subscribe();
        fixture
            .controller
            .fail_saves
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let error = fixture
            .controller
            .connect(offer_url(DESK_B), "Phone".into())
            .expect_err("the save fails");
        fixture
            .controller
            .fail_saves
            .store(false, std::sync::atomic::Ordering::SeqCst);

        assert_eq!(error.to_string(), SAVE_FAILURE);
        assert_eq!(fixture.running(), None, "a link runs after the failure");
        assert_eq!(fixture.saved(), Some((DESK_A.to_string(), false)));
        let status = next_status(&mut received).expect("a status event");
        assert!(!status.connected);
        assert!(!status.paired);
        // Names no computer, so no "other computer" filter can drop it.
        assert_eq!(status.server_id, None);
        assert!(next_status(&mut received).is_none(), "more than one status");
    }

    /// Race (c): the old loop already checked its stop flag and is writing
    /// the profile when `connect` replaces it. The write holds the profile
    /// lock, so `connect` saves the new computer after it, never before.
    #[test]
    fn a_loop_write_in_flight_does_not_outlive_the_next_connect() {
        let fixture = Fixture::new();
        let _entered = fixture.runtime.enter();
        fixture
            .controller
            .save_profile(&profile_for(DESK_A, false))
            .expect("store A");
        fixture.controller.resume().expect("nothing to resume");
        fixture
            .controller
            .connect(offer_url(DESK_A), "Phone".into())
            .expect("connect A");
        // The old loop's view of the profile, sharing its stop flag.
        let old_loop = {
            let guard = fixture.controller.runtime.lock().expect("runtime lock");
            LoopProfile {
                store: fixture.controller.profile_store.clone(),
                lock: Arc::clone(&fixture.controller.profile_lock),
                stop: guard.as_ref().expect("A runs").stop.subscribe(),
            }
        };

        let writing = std::sync::Barrier::new(2);
        let handle = fixture.runtime.handle();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                old_loop
                    .write(|store| {
                        // Past the stop check: let `connect` run now.
                        writing.wait();
                        // Long enough for `connect` to stop this loop and
                        // reach its save; without the lock it would save B
                        // first and this write would land over it.
                        std::thread::sleep(Duration::from_millis(100));
                        store.mark_paired()
                    })
                    .expect("old loop write");
            });
            scope.spawn(|| {
                let _entered = handle.enter();
                writing.wait();
                fixture
                    .controller
                    .connect(offer_url(DESK_B), "Phone".into())
                    .expect("connect B");
            });
        });

        assert_eq!(fixture.saved(), Some((DESK_B.to_string(), false)));
        assert_eq!(fixture.running().as_deref(), Some(DESK_B));
        // Its later writes see the stop and do nothing.
        old_loop.mark_paired().expect("late write");
        assert_eq!(fixture.saved(), Some((DESK_B.to_string(), false)));
    }

    #[test]
    fn a_request_lost_with_the_link_has_an_unknown_outcome() {
        let mut pending = HashMap::new();
        let (sender, mut receiver) = oneshot::channel();
        pending.insert("req_1".to_string(), sender);
        fail_pending(&mut pending, "Desktop connection was closed");
        let error = receiver.try_recv().expect("answered").expect_err("failed");
        assert_eq!(error.code, "bridge_outcome_unknown");
        assert_eq!(error.message, "Desktop connection was closed");
        assert!(pending.is_empty());
    }

    fn end_text(
        status: &Arc<Mutex<BridgeClientStatus>>,
        error: Option<&AppError>,
    ) -> Option<String> {
        unpaired_session_end(status, error).map(|error| error.to_string())
    }

    #[test]
    fn an_unpaired_session_end_keeps_the_denial_code() {
        let status = connected_to(DESK_A);
        {
            let mut current = status.lock().unwrap();
            current.paired = false;
            current.last_error = Some("Pairing was not approved".into());
            current.last_error_code = Some("pairing_declined".into());
        }
        assert_eq!(
            unpaired_session_end(&status, None).map(|error| error.code()),
            Some("pairing_declined")
        );
        // The Host closed abruptly after its refusal: the refusal still wins.
        let dropped = AppError::message("Relay read failed");
        assert_eq!(
            unpaired_session_end(&status, Some(&dropped)).map(|error| error.code()),
            Some("pairing_declined")
        );
        status.lock().unwrap().last_error_code = Some("from_a_newer_host".into());
        assert_eq!(
            unpaired_session_end(&status, None).map(|error| error.code()),
            Some("message")
        );
        status.lock().unwrap().last_error = None;
        assert_eq!(
            unpaired_session_end(&status, None).map(|error| error.code()),
            Some("pairing_ended")
        );
    }

    #[test]
    fn a_pair_denied_without_a_code_still_parses() {
        let message: BridgeMessage =
            serde_json::from_str(r#"{"type":"pair_denied","request_id":"pair_1","reason":"no"}"#)
                .expect("parse");
        assert_eq!(
            message,
            BridgeMessage::PairDenied {
                request_id: "pair_1".into(),
                reason: "no".into(),
                code: None,
            }
        );
        let raw = serde_json::to_string(&message).expect("encode");
        assert!(!raw.contains("code"), "{raw}");
    }

    #[test]
    fn only_an_unpaired_session_ends_the_loop() {
        let status = connected_to(DESK_A);
        assert!(unpaired_session_end(&status, None).is_none());
        status.lock().unwrap().paired = false;
        status.lock().unwrap().last_error = None;
        assert_eq!(end_text(&status, None).as_deref(), Some(PAIRING_ENDED));
        status.lock().unwrap().last_error = Some("Pairing was not approved".into());
        assert_eq!(
            end_text(&status, None).as_deref(),
            Some("Pairing was not approved")
        );
        let error = AppError::message("Relay read failed");
        assert_eq!(
            end_text(&status, Some(&error)).as_deref(),
            Some("Relay read failed")
        );
    }

    type HostSocket = crate::relay::WebSocketStream<tokio::net::TcpStream>;

    /// A loop for `DESK_A` whose Relay is `endpoint`.
    fn loop_parts(
        endpoint: &str,
        host_key: &SecretKey,
        dir: &std::path::Path,
        paired: bool,
        stop: &watch::Receiver<bool>,
    ) -> (ClientConnection, Arc<Mutex<BridgeClientStatus>>) {
        let offer = BridgeOffer {
            v: 1,
            server_id: DESK_A.to_string(),
            host_public_key_b64: URL_SAFE_NO_PAD.encode(host_key.public_key().as_bytes()),
            relay: crate::protocol::RelayOffer {
                endpoint: endpoint.to_string(),
            },
            host_name: "Desk".to_string(),
            pin: false,
        };
        let status = Arc::new(Mutex::new(BridgeClientStatus {
            paired,
            server_id: Some(DESK_A.into()),
            ..BridgeClientStatus::disconnected()
        }));
        let connection = ClientConnection {
            offer,
            identity: BridgeClientIdentity::create(),
            device_name: "Tablet".to_string(),
            auth_timeout: AUTH_TIMEOUT,
            profile_store: LoopProfile {
                store: BridgeClientProfileStore::at_path(dir.to_path_buf()),
                lock: Arc::new(Mutex::new(())),
                stop: stop.clone(),
            },
        };
        (connection, status)
    }

    async fn fake_relay() -> (tokio::net::TcpListener, String) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let endpoint = String::from("ws://") + &listener.local_addr().expect("addr").to_string();
        (listener, endpoint)
    }

    /// Accepts the client's next connection and answers its E2EE hello the
    /// way the Host does.
    async fn accept_session(
        listener: &tokio::net::TcpListener,
        host_key: &SecretKey,
    ) -> (HostSocket, SessionCipher) {
        let (stream, _) = tokio::time::timeout(Duration::from_secs(10), listener.accept())
            .await
            .expect("the client connects")
            .expect("accept");
        let mut socket = tokio_tungstenite::accept_async(stream)
            .await
            .expect("upgrade");
        let hello = match next_frame(&mut socket).await.expect("hello") {
            RelayFrame::Text(hello) => hello,
            other => panic!("expected e2ee_hello, got {other:?}"),
        };
        let key = match serde_json::from_str(&hello).expect("parse hello") {
            E2eeHandshake::E2eeHello { key } => key,
            other => panic!("expected e2ee_hello, got {other:?}"),
        };
        let key: [u8; 32] = base64::engine::general_purpose::STANDARD
            .decode(key)
            .expect("base64")
            .try_into()
            .expect("32 bytes");
        send_text(
            &mut socket,
            serde_json::to_string(&E2eeHandshake::E2eeReady).expect("ready"),
        )
        .await
        .expect("send ready");
        let cipher = SessionCipher::from_keys(host_key, &PublicKey::from(key));
        (socket, cipher)
    }

    async fn read_message(socket: &mut HostSocket, cipher: &SessionCipher) -> BridgeMessage {
        let frame = tokio::time::timeout(Duration::from_secs(10), next_frame(socket))
            .await
            .expect("a frame in time")
            .expect("read");
        match frame {
            RelayFrame::Binary(frame) => {
                serde_json::from_slice(&cipher.decrypt(&frame).expect("decrypt")).expect("parse")
            }
            other => panic!("expected a binary frame, got {other:?}"),
        }
    }

    async fn send_message(
        socket: &mut HostSocket,
        cipher: &SessionCipher,
        message: &BridgeMessage,
    ) {
        let raw = serde_json::to_vec(message).expect("encode");
        send_binary(socket, cipher.encrypt(&raw).expect("encrypt"))
            .await
            .expect("send");
    }

    #[tokio::test]
    async fn an_unpaired_session_that_ends_sends_no_new_pairing_request() {
        let (listener, endpoint) = fake_relay().await;
        let host_key = SecretKey::generate(&mut crypto_box::aead::OsRng);
        let dir = test_dir();
        let (events, _) = broadcast::channel(64);
        let (stop_tx, stop) = watch::channel(false);
        let (connection, status) = loop_parts(&endpoint, &host_key, &dir, false, &stop);
        let (_commands, command_rx) = mpsc::channel(4);
        let client = tokio::spawn(run_client_loop(
            events,
            connection,
            Arc::clone(&status),
            command_rx,
            stop,
        ));

        let (mut socket, cipher) = accept_session(&listener, &host_key).await;
        assert!(matches!(
            read_message(&mut socket, &cipher).await,
            BridgeMessage::PairRequest { .. }
        ));
        // The desktop declines, and the Host ends the connection.
        send_message(
            &mut socket,
            &cipher,
            &BridgeMessage::PairDenied {
                request_id: "pair_host".into(),
                reason: "Pairing was not approved".into(),
                code: Some("pairing_declined".into()),
            },
        )
        .await;
        socket.close(None).await.expect("close");

        // The loop stops instead of reconnecting with a new request.
        tokio::time::timeout(RECONNECT_DELAY * 3, client)
            .await
            .expect("the loop ended")
            .expect("join");
        assert!(
            tokio::time::timeout(RECONNECT_DELAY * 2, listener.accept())
                .await
                .is_err(),
            "the unpaired client reconnected"
        );
        let current = status.lock().unwrap().clone();
        assert!(!current.connected);
        assert_eq!(
            current.last_error.as_deref(),
            Some("Pairing was not approved")
        );
        assert_eq!(current.last_error_code.as_deref(), Some("pairing_declined"));
        drop(stop_tx);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_paired_session_holds_rpcs_until_server_info_and_reconnects() {
        let (listener, endpoint) = fake_relay().await;
        let host_key = SecretKey::generate(&mut crypto_box::aead::OsRng);
        let dir = test_dir();
        let (events, _) = broadcast::channel(64);
        let (stop_tx, stop) = watch::channel(false);
        let (connection, status) = loop_parts(&endpoint, &host_key, &dir, true, &stop);
        let (commands, command_rx) = mpsc::channel(4);
        let client = tokio::spawn(run_client_loop(
            events,
            connection,
            Arc::clone(&status),
            command_rx,
            stop,
        ));

        let (mut socket, cipher) = accept_session(&listener, &host_key).await;
        assert!(matches!(
            read_message(&mut socket, &cipher).await,
            BridgeMessage::Hello { .. }
        ));
        // An RPC issued while the Host still checks the device proof.
        let (response_tx, response) = oneshot::channel();
        commands
            .send(ClientCommand::Rpc {
                id: "req_1".into(),
                method: "vault_info".into(),
                params: Value::Null,
                response: response_tx,
            })
            .await
            .expect("queue the RPC");
        assert!(
            tokio::time::timeout(Duration::from_millis(300), next_frame(&mut socket))
                .await
                .is_err(),
            "the RPC went out before server_info"
        );
        send_message(
            &mut socket,
            &cipher,
            &BridgeMessage::ServerInfo {
                server_id: DESK_A.into(),
                host_name: "Desk".into(),
                app_version: "0".into(),
                vault_name: None,
                capabilities: Vec::new(),
            },
        )
        .await;
        match read_message(&mut socket, &cipher).await {
            BridgeMessage::Rpc { id, method, .. } => {
                assert_eq!(id, "req_1");
                assert_eq!(method, "vault_info");
            }
            other => panic!("expected the held RPC, got {other:?}"),
        }
        send_message(
            &mut socket,
            &cipher,
            &BridgeMessage::RpcResult {
                id: "req_1".into(),
                ok: true,
                data: Some(serde_json::json!({ "ok": 1 })),
                error: None,
            },
        )
        .await;
        let result = tokio::time::timeout(Duration::from_secs(10), response)
            .await
            .expect("an answer in time")
            .expect("not cancelled")
            .expect("ok");
        assert_eq!(result, serde_json::json!({ "ok": 1 }));

        // A paired session that drops reconnects on its own.
        socket.close(None).await.expect("close");
        assert!(
            tokio::time::timeout(RECONNECT_DELAY * 5, listener.accept())
                .await
                .is_ok(),
            "the paired client did not reconnect"
        );
        stop_tx.send(true).expect("stop");
        let _ = tokio::time::timeout(Duration::from_secs(5), client).await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Waits until `check` holds for the status, for up to 5 s.
    async fn wait_for_status(
        status: &Arc<Mutex<BridgeClientStatus>>,
        check: impl Fn(&BridgeClientStatus) -> bool,
    ) -> BridgeClientStatus {
        for _ in 0..250 {
            let current = status.lock().unwrap().clone();
            if check(&current) {
                return current;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        status.lock().unwrap().clone()
    }

    /// Queues one RPC and returns where its answer arrives.
    async fn queue_rpc(
        commands: &mpsc::Sender<ClientCommand>,
        id: &str,
    ) -> oneshot::Receiver<Result<Value, RpcError>> {
        let (response_tx, response) = oneshot::channel();
        commands
            .send(ClientCommand::Rpc {
                id: id.into(),
                method: "vault_info".into(),
                params: Value::Null,
                response: response_tx,
            })
            .await
            .expect("queue the RPC");
        response
    }

    async fn rpc_error(response: oneshot::Receiver<Result<Value, RpcError>>) -> RpcError {
        tokio::time::timeout(Duration::from_secs(5), response)
            .await
            .expect("an answer in time")
            .expect("not cancelled")
            .expect_err("failed")
    }

    #[test]
    fn an_offline_sign_in_between_two_timeouts_is_not_two_in_a_row() {
        let mut timeouts = AuthTimeouts::default();
        assert!(!timeouts.relay_session_ended(Some("auth_timeout")));
        // The LAN link signed the device in between the two Relay timeouts.
        timeouts.authenticated();
        assert!(!timeouts.relay_session_ended(Some("auth_timeout")));
        assert!(timeouts.relay_session_ended(Some("auth_timeout")));

        let mut timeouts = AuthTimeouts::default();
        assert!(!timeouts.relay_session_ended(Some("auth_timeout")));
        assert!(!timeouts.relay_session_ended(None));
        assert!(!timeouts.relay_session_ended(Some("auth_timeout")));
        assert!(AuthTimeouts::default().relay_session_ended(Some("unauthorized")));
    }

    #[tokio::test]
    async fn a_call_without_a_link_says_it_was_not_sent() {
        let dir = test_dir();
        let (events, _) = broadcast::channel(4);
        let controller = BridgeClientController::new(dir.clone(), events);
        let error = controller
            .rpc("vault_info".into(), Value::Null)
            .await
            .expect_err("no link");
        assert_eq!(error.code, "bridge_not_sent");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn two_unanswered_hellos_in_a_row_stop_the_loop_and_ask_for_pairing() {
        let (listener, endpoint) = fake_relay().await;
        let host_key = SecretKey::generate(&mut crypto_box::aead::OsRng);
        let dir = test_dir();
        let (events, _) = broadcast::channel(64);
        let (stop_tx, stop) = watch::channel(false);
        let (mut connection, status) = loop_parts(&endpoint, &host_key, &dir, true, &stop);
        // AUTH_TIMEOUT is 15 s; the test does not wait that long.
        connection.auth_timeout = Duration::from_millis(300);
        let (commands, command_rx) = mpsc::channel(4);
        let client = tokio::spawn(run_client_loop(
            events,
            connection,
            Arc::clone(&status),
            command_rx,
            stop,
        ));

        // A Host that never answers the hello. The first timeout is retried,
        // and its text does not ask for pairing again.
        let (mut first, cipher) = accept_session(&listener, &host_key).await;
        assert!(matches!(
            read_message(&mut first, &cipher).await,
            BridgeMessage::Hello { .. }
        ));
        // The held RPC never reached the Host: it says so, whatever ended
        // the session; the timeout itself is in the status.
        let error = rpc_error(queue_rpc(&commands, "req_1").await).await;
        assert_eq!(error.code, "bridge_not_sent");
        let current = wait_for_status(&status, |s| s.last_error_code.is_some()).await;
        assert_eq!(current.last_error_code.as_deref(), Some("auth_timeout"));
        assert!(!current.needs_repair);

        // The second one in a row stops the loop on `needs_repair`.
        let (mut second, cipher) = accept_session(&listener, &host_key).await;
        assert!(matches!(
            read_message(&mut second, &cipher).await,
            BridgeMessage::Hello { .. }
        ));
        tokio::time::timeout(Duration::from_secs(5), client)
            .await
            .expect("the loop ended")
            .expect("join");
        let current = status.lock().unwrap().clone();
        assert!(current.needs_repair);
        assert!(
            current.paired,
            "the stored pairing stays until the user pairs again"
        );
        assert_eq!(current.last_error_code.as_deref(), Some("unauthorized"));
        assert!(
            tokio::time::timeout(RECONNECT_DELAY * 2, listener.accept())
                .await
                .is_err(),
            "the client reconnected after asking for pairing"
        );
        drop((first, second, stop_tx));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_hello_the_host_refuses_asks_for_pairing_at_once() {
        let (listener, endpoint) = fake_relay().await;
        let host_key = SecretKey::generate(&mut crypto_box::aead::OsRng);
        let dir = test_dir();
        let (events, _) = broadcast::channel(64);
        let (stop_tx, stop) = watch::channel(false);
        // The full AUTH_TIMEOUT: the refusal, not the timer, ends the session.
        let (connection, status) = loop_parts(&endpoint, &host_key, &dir, true, &stop);
        let (commands, command_rx) = mpsc::channel(4);
        let client = tokio::spawn(run_client_loop(
            events,
            connection,
            Arc::clone(&status),
            command_rx,
            stop,
        ));

        let (mut socket, cipher) = accept_session(&listener, &host_key).await;
        assert!(matches!(
            read_message(&mut socket, &cipher).await,
            BridgeMessage::Hello { .. }
        ));
        let response = queue_rpc(&commands, "req_1").await;
        // Let the loop take the RPC into its queue first.
        tokio::time::sleep(Duration::from_millis(100)).await;
        send_message(
            &mut socket,
            &cipher,
            &BridgeMessage::PairDenied {
                request_id: String::new(),
                reason: "This device is not paired with this desktop".into(),
                code: Some("unauthorized".into()),
            },
        )
        .await;
        // The socket stays open: the client ends the session by itself.
        tokio::time::timeout(Duration::from_secs(5), client)
            .await
            .expect("the loop ended at once")
            .expect("join");
        let current = status.lock().unwrap().clone();
        assert!(current.needs_repair);
        assert_eq!(current.last_error_code.as_deref(), Some("unauthorized"));
        assert_eq!(
            current.last_error.as_deref(),
            Some("This device is not paired with this desktop")
        );
        assert_eq!(rpc_error(response).await.code, "bridge_not_sent");
        assert!(
            tokio::time::timeout(RECONNECT_DELAY * 2, listener.accept())
                .await
                .is_err(),
            "the client reconnected after the refusal"
        );
        drop((socket, stop_tx));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn server_info_in_time_keeps_the_session_past_the_deadline() {
        let (listener, endpoint) = fake_relay().await;
        let host_key = SecretKey::generate(&mut crypto_box::aead::OsRng);
        let dir = test_dir();
        let (events, _) = broadcast::channel(64);
        let (stop_tx, stop) = watch::channel(false);
        let (mut connection, status) = loop_parts(&endpoint, &host_key, &dir, true, &stop);
        connection.auth_timeout = Duration::from_millis(300);
        let (commands, command_rx) = mpsc::channel(4);
        let client = tokio::spawn(run_client_loop(
            events,
            connection,
            Arc::clone(&status),
            command_rx,
            stop,
        ));

        let (mut socket, cipher) = accept_session(&listener, &host_key).await;
        assert!(matches!(
            read_message(&mut socket, &cipher).await,
            BridgeMessage::Hello { .. }
        ));
        send_message(
            &mut socket,
            &cipher,
            &BridgeMessage::ServerInfo {
                server_id: DESK_A.into(),
                host_name: "Desk".into(),
                app_version: "0".into(),
                vault_name: None,
                capabilities: Vec::new(),
            },
        )
        .await;
        // Well past the deadline the session still runs and answers.
        tokio::time::sleep(Duration::from_millis(900)).await;
        let response = queue_rpc(&commands, "req_1").await;
        match read_message(&mut socket, &cipher).await {
            BridgeMessage::Rpc { id, .. } => assert_eq!(id, "req_1"),
            other => panic!("expected the RPC, got {other:?}"),
        }
        send_message(
            &mut socket,
            &cipher,
            &BridgeMessage::RpcResult {
                id: "req_1".into(),
                ok: true,
                data: Some(serde_json::json!({ "ok": 1 })),
                error: None,
            },
        )
        .await;
        let result = tokio::time::timeout(Duration::from_secs(5), response)
            .await
            .expect("an answer in time")
            .expect("not cancelled")
            .expect("ok");
        assert_eq!(result, serde_json::json!({ "ok": 1 }));
        let current = status.lock().unwrap().clone();
        assert!(current.connected);
        assert!(!current.needs_repair);
        assert_eq!(current.last_error_code, None);
        stop_tx.send(true).expect("stop");
        let _ = tokio::time::timeout(Duration::from_secs(5), client).await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_refusal_then_an_abrupt_close_keeps_the_refusal() {
        let (listener, endpoint) = fake_relay().await;
        let host_key = SecretKey::generate(&mut crypto_box::aead::OsRng);
        let dir = test_dir();
        let (events, _) = broadcast::channel(64);
        let (stop_tx, stop) = watch::channel(false);
        let (connection, status) = loop_parts(&endpoint, &host_key, &dir, false, &stop);
        let (_commands, command_rx) = mpsc::channel(4);
        let client = tokio::spawn(run_client_loop(
            events,
            connection,
            Arc::clone(&status),
            command_rx,
            stop,
        ));

        let (mut socket, cipher) = accept_session(&listener, &host_key).await;
        assert!(matches!(
            read_message(&mut socket, &cipher).await,
            BridgeMessage::PairRequest { .. }
        ));
        send_message(
            &mut socket,
            &cipher,
            &BridgeMessage::PairDenied {
                request_id: "pair_host".into(),
                reason: "Pairing was not approved".into(),
                code: Some("pairing_declined".into()),
            },
        )
        .await;
        // No close frame: the TCP connection just drops.
        drop(socket);

        tokio::time::timeout(RECONNECT_DELAY * 3, client)
            .await
            .expect("the loop ended")
            .expect("join");
        let current = status.lock().unwrap().clone();
        assert_eq!(current.last_error_code.as_deref(), Some("pairing_declined"));
        assert_eq!(
            current.last_error.as_deref(),
            Some("Pairing was not approved")
        );
        drop(stop_tx);
        let _ = std::fs::remove_dir_all(dir);
    }

    struct RecordingSink(mpsc::UnboundedSender<BridgeMessage>);

    impl OfflineSink for RecordingSink {
        async fn send_message(
            &mut self,
            _cipher: &SessionCipher,
            message: &BridgeMessage,
        ) -> Result<(), AppError> {
            let _ = self.0.send(message.clone());
            Ok(())
        }
    }

    /// A sink whose writes fail, as a reset direct stream does.
    struct FailingSink;

    impl OfflineSink for FailingSink {
        async fn send_message(
            &mut self,
            _cipher: &SessionCipher,
            _message: &BridgeMessage,
        ) -> Result<(), AppError> {
            Err(AppError::message("direct stream reset"))
        }
    }

    /// How a test ends an offline session once its RPC went out.
    #[derive(Clone, Copy)]
    enum OfflineEnd {
        InboxClosed,
        InboxError,
        Stop,
    }

    /// Sends one RPC through an offline session, ends the session as `end`
    /// says once the RPC is out, and returns how the session and the RPC
    /// ended.
    async fn offline_rpc_outcome(end: OfflineEnd) -> (Result<(), AppError>, RpcError) {
        let dir = test_dir();
        let (events, _) = broadcast::channel(64);
        let (stop_tx, mut stop) = watch::channel(false);
        let status = connected_to(DESK_A);
        let profile = LoopProfile {
            store: BridgeClientProfileStore::at_path(dir.clone()),
            lock: Arc::new(Mutex::new(())),
            stop: stop.clone(),
        };
        let key = SecretKey::generate(&mut crypto_box::aead::OsRng);
        let cipher = SessionCipher::from_keys(&key, &key.public_key());
        let (sent_tx, mut sent) = mpsc::unbounded_channel();
        let mut sink = RecordingSink(sent_tx);
        let (inbox_tx, mut inbox) = mpsc::channel(4);
        let (commands, mut command_rx) = mpsc::channel(4);
        let (response_tx, response) = oneshot::channel();
        let link = async move {
            commands
                .send(ClientCommand::Rpc {
                    id: "req_1".into(),
                    method: "paper_import_local_pdf".into(),
                    params: Value::Null,
                    response: response_tx,
                })
                .await
                .expect("queue the RPC");
            assert!(matches!(sent.recv().await, Some(BridgeMessage::Rpc { .. })));
            // The session ends before the Host answers.
            let mut inbox_tx = Some(inbox_tx);
            match end {
                OfflineEnd::InboxClosed => drop(inbox_tx.take()),
                OfflineEnd::InboxError => inbox_tx
                    .as_ref()
                    .expect("inbox")
                    .send(Err(AppError::message("direct stream reset")))
                    .await
                    .expect("send the error"),
                OfflineEnd::Stop => stop_tx.send(true).expect("stop"),
            }
            (commands, inbox_tx, stop_tx)
        };
        let (result, _kept) = tokio::join!(
            run_offline_rpcs(
                &events,
                &mut sink,
                &cipher,
                &mut inbox,
                &status,
                &profile,
                &mut command_rx,
                &mut stop,
            ),
            link,
        );
        let error = rpc_error(response).await;
        let _ = std::fs::remove_dir_all(dir);
        (result, error)
    }

    #[tokio::test]
    async fn an_offline_request_lost_with_the_link_has_an_unknown_outcome() {
        let (result, error) = offline_rpc_outcome(OfflineEnd::InboxClosed).await;
        result.expect("the session ends");
        assert_eq!(error.code, "bridge_outcome_unknown");
    }

    #[tokio::test]
    async fn an_offline_session_that_stops_or_fails_leaves_no_request_waiting() {
        let (result, error) = offline_rpc_outcome(OfflineEnd::Stop).await;
        result.expect("a stop ends the session cleanly");
        assert_eq!(error.code, "bridge_outcome_unknown");
        let (result, error) = offline_rpc_outcome(OfflineEnd::InboxError).await;
        assert_eq!(
            result
                .expect_err("the inbox error ends the session")
                .to_string(),
            "direct stream reset"
        );
        assert_eq!(error.code, "bridge_outcome_unknown");
    }

    #[tokio::test]
    async fn a_failed_offline_write_ends_the_session_with_its_error() {
        let dir = test_dir();
        let (events, _) = broadcast::channel(64);
        let (_stop_tx, mut stop) = watch::channel(false);
        let status = connected_to(DESK_A);
        let profile = LoopProfile {
            store: BridgeClientProfileStore::at_path(dir.clone()),
            lock: Arc::new(Mutex::new(())),
            stop: stop.clone(),
        };
        let key = SecretKey::generate(&mut crypto_box::aead::OsRng);
        let cipher = SessionCipher::from_keys(&key, &key.public_key());
        let (_inbox_tx, mut inbox) = mpsc::channel(4);
        let (commands, mut command_rx) = mpsc::channel(4);
        let response = queue_rpc(&commands, "req_1").await;
        let result = tokio::time::timeout(
            Duration::from_secs(5),
            run_offline_rpcs(
                &events,
                &mut FailingSink,
                &cipher,
                &mut inbox,
                &status,
                &profile,
                &mut command_rx,
                &mut stop,
            ),
        )
        .await
        .expect("the session ends");
        assert_eq!(
            result.expect_err("the write error").to_string(),
            "direct stream reset"
        );
        assert_eq!(rpc_error(response).await.code, "bridge_outcome_unknown");
        let _ = std::fs::remove_dir_all(dir);
    }
}
