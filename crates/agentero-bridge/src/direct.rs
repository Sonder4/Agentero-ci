//! Direct (peer-to-peer) Bridge path over iroh QUIC.
//!
//! The Relay WebSocket stays the control channel and fallback. After E2EE and
//! device authentication succeed on the Relay, the Host sends a `direct_offer`
//! (its iroh endpoint id, a one-time session token and its candidate
//! addresses) inside the encrypted channel, so candidates cannot be forged or
//! altered by the Relay. A single iroh endpoint races available routes and
//! migrates its connection as network conditions change.
//!
//! The configured private iroh relay supports address discovery and fallback.
//! Endpoint identity and a single-use token bind each QUIC link to its Bridge session.

#[cfg(feature = "client")]
use super::identity::BridgeClientIdentity;
#[cfg(any(feature = "host", test))]
use super::identity::{verify_device_challenge, BridgeDeviceStore, BridgeIdentity};
#[cfg(any(feature = "client", feature = "host", test))]
use super::messages::DirectCandidate;
use super::messages::{BridgeMessage, CandidateKind, PathKind, PathProbe, SecretString};
use super::SessionCipher;
use crate::direct_network::{relay_dns, LanFirst};
use agentero_core::error::AppError;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
#[cfg(any(feature = "host", test))]
use crypto_box::aead::rand_core::RngCore;
#[cfg(any(feature = "host", test))]
use crypto_box::PublicKey;
use futures_util::StreamExt;
use iroh::endpoint::{
    presets, Connection, IdleTimeout, QuicTransportConfig, RecvStream, SendStream, VarInt,
};
#[cfg(feature = "client")]
use iroh::EndpointAddr;
pub use iroh::EndpointId;
use iroh::Watcher;
use iroh::{Endpoint, RelayConfig, RelayMap, RelayMode, RelayUrl, SecretKey, TransportAddr};
use iroh_mdns_address_lookup::MdnsAddressLookup;
use serde::{Deserialize, Serialize};
#[cfg(any(feature = "host", test))]
use std::collections::HashMap;
use std::collections::{BTreeMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
#[cfg(any(feature = "host", test))]
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;
#[cfg(feature = "client")]
use std::time::Instant;
use tokio::sync::mpsc;

/// ALPN of the direct Bridge stream. Bump the suffix on incompatible changes.
pub const DIRECT_ALPN: &[u8] = b"agentero/bridge-direct/1";
/// Whole probe round, from the first dial to the decision.
pub const PROBE_DEADLINE: Duration = Duration::from_secs(3);
pub const OFFLINE_CONNECT_DEADLINE: Duration = Duration::from_secs(10);
/// Upper bound for one length-prefixed frame on the direct stream.
pub const MAX_DIRECT_FRAME: usize = 16 * 1024 * 1024;
/// Unacknowledged sequenced messages kept for retransmission.
pub const MAX_UNACKED: usize = 1024;
const KEEP_ALIVE: Duration = Duration::from_secs(2);
const IDLE_TIMEOUT: Duration = Duration::from_secs(8);

/// The iroh relay named by the WebSocket relay (Host) or by an offer (client).
pub fn relay_config(url: &str, token: Option<&SecretString>) -> Result<RelayConfig, AppError> {
    let url: RelayUrl = url
        .parse()
        .map_err(|error| err("Invalid iroh relay URL", error))?;
    let config = RelayConfig::from(url);
    Ok(match token {
        Some(token) => config.with_auth_token(token.0.clone()),
        None => config,
    })
}

fn err(context: &str, error: impl std::fmt::Display) -> AppError {
    AppError::message(format!("{context}: {error}"))
}

// ---------------------------------------------------------------------------
// Candidates
// ---------------------------------------------------------------------------

/// Classifies an interface address. Loopback, link-local, ULA, multicast,
/// documentation and unspecified addresses are never advertised.
pub fn classify_ip(ip: IpAddr) -> Option<CandidateKind> {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            if v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                || o[0] == 0
                || o[0] >= 240
            {
                None
            } else if v4.is_private() || (o[0] == 100 && (o[1] & 0xc0) == 64) {
                // RFC 1918 and RFC 6598 (CGNAT, e.g. Tailscale-style overlays).
                Some(CandidateKind::Ipv4Lan)
            } else {
                Some(CandidateKind::Ipv4Public)
            }
        }
        IpAddr::V6(v6) => {
            let seg = v6.segments();
            // Global unicast is 2000::/3; skip documentation 2001:db8::/32.
            let global = (seg[0] & 0xe000) == 0x2000 && !(seg[0] == 0x2001 && seg[1] == 0x0db8);
            global.then_some(CandidateKind::Ipv6Global)
        }
    }
}

// ---------------------------------------------------------------------------
// Endpoint
// ---------------------------------------------------------------------------

fn transport_config() -> QuicTransportConfig {
    let mut builder = QuicTransportConfig::builder().keep_alive_interval(KEEP_ALIVE);
    if let Ok(timeout) = IdleTimeout::try_from(IDLE_TIMEOUT) {
        builder = builder.max_idle_timeout(Some(timeout));
    }
    builder.build()
}

/// Binds an iroh endpoint on the given sockets. `relays` is `None` for a link
/// that must stay off relays. A Host starts with an empty map and fills it once
/// it knows its relay (see `DirectHost::set_relay`).
pub async fn bind_endpoint(
    secret: SecretKey,
    v4: Option<SocketAddr>,
    v6: Option<SocketAddr>,
    relays: Option<RelayMap>,
    advertise: bool,
) -> Result<Endpoint, AppError> {
    async fn attempt(
        secret: SecretKey,
        addrs: &[SocketAddr],
        relays: Option<RelayMap>,
        advertise: bool,
    ) -> Result<Endpoint, AppError> {
        let dns = relays.is_some().then(relay_dns);
        let relay_mode = relays.map_or(RelayMode::Disabled, RelayMode::Custom);
        let mut builder = Endpoint::builder(presets::Minimal)
            .relay_mode(relay_mode)
            .clear_address_lookup()
            .secret_key(secret)
            .alpns(vec![DIRECT_ALPN.to_vec()])
            .transport_config(transport_config());
        if let Some(dns) = dns {
            builder = builder.dns_resolver(dns);
        }
        match netwatch::netmon::Monitor::new().await {
            Ok(monitor) => builder = builder.path_selector(Arc::new(LanFirst(monitor))),
            Err(error) => log::debug!("Bridge using iroh default path selection: {error}"),
        }
        for addr in addrs {
            builder = builder
                .bind_addr(*addr)
                .map_err(|e| err("Direct endpoint address rejected", e))?;
        }
        let endpoint = builder
            .bind()
            .await
            .map_err(|e| err("Direct endpoint bind failed", e))?;
        match MdnsAddressLookup::builder()
            .service_name("agentero-bridge")
            .advertise(advertise)
            .build(endpoint.id())
        {
            Ok(discovery) => match endpoint.address_lookup() {
                Ok(lookups) => lookups.add(discovery),
                Err(error) => log::warn!("bridge mDNS lookup unavailable: {error}"),
            },

            Err(error) => log::warn!("bridge mDNS discovery unavailable: {error}"),
        }
        Ok(endpoint)
    }
    let all: Vec<SocketAddr> = v4.into_iter().chain(v6).collect();
    match attempt(secret.clone(), &all, relays.clone(), advertise).await {
        Ok(endpoint) => Ok(endpoint),
        Err(error) if v4.is_some() && v6.is_some() => {
            log::debug!("bridge direct: dual-stack bind failed ({error}); retrying IPv4 only");
            attempt(
                secret,
                &[v4.unwrap_or_else(|| SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)))],
                relays,
                advertise,
            )
            .await
        }
        Err(error) => Err(error),
    }
}

pub fn any_v4() -> SocketAddr {
    SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0))
}

pub fn any_v6() -> SocketAddr {
    SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0))
}

#[cfg(any(feature = "host", test))]
pub fn new_token() -> String {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use crypto_box::aead::rand_core::RngCore;
    let mut bytes = [0_u8; 32];
    crypto_box::aead::OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

#[cfg(any(feature = "host", test))]
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0_u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(any(feature = "host", test))]
fn paired_device<'a>(
    devices: &'a [super::identity::BridgeDevice],
    device_id: &str,
    public_key_b64: &str,
) -> Option<&'a super::identity::BridgeDevice> {
    devices.iter().find(|device| {
        device.device_id == device_id && !device.revoked && device.public_key_b64 == public_key_b64
    })
}

pub fn offline_auth_payload(
    nonce: &[u8],
    host_endpoint_id: &str,
    client_endpoint_id: &str,
    device_id: &str,
    client_e2ee_key_b64: &str,
) -> Vec<u8> {
    let mut payload = b"agentero-bridge-offline-v1".to_vec();
    for value in [
        nonce,
        host_endpoint_id.as_bytes(),
        client_endpoint_id.as_bytes(),
        device_id.as_bytes(),
        client_e2ee_key_b64.as_bytes(),
    ] {
        payload.extend_from_slice(&(value.len() as u32).to_be_bytes());
        payload.extend_from_slice(value);
    }
    payload
}

// ---------------------------------------------------------------------------
// Framing
// ---------------------------------------------------------------------------

pub async fn write_frame(send: &mut SendStream, bytes: &[u8]) -> Result<(), AppError> {
    if bytes.len() > MAX_DIRECT_FRAME {
        return Err(AppError::message("Direct frame is too large"));
    }
    let len = u32::try_from(bytes.len()).map_err(|e| err("Direct frame length", e))?;
    send.write_all(&len.to_be_bytes())
        .await
        .map_err(|e| err("Direct write failed", e))?;
    send.write_all(bytes)
        .await
        .map_err(|e| err("Direct write failed", e))
}

pub async fn read_frame(recv: &mut RecvStream) -> Result<Vec<u8>, AppError> {
    let mut len = [0_u8; 4];
    recv.read_exact(&mut len)
        .await
        .map_err(|e| err("Direct read failed", e))?;
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_DIRECT_FRAME {
        return Err(AppError::message("Direct frame is too large"));
    }
    let mut buf = vec![0_u8; len];
    recv.read_exact(&mut buf)
        .await
        .map_err(|e| err("Direct read failed", e))?;
    Ok(buf)
}

/// First frame on a direct stream (inside QUIC TLS, before any Bridge frame).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DirectHello {
    pub v: u8,
    pub session: String,
    pub token: String,
    pub path: PathKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<DirectAuth>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "mode")]
pub enum DirectAuth {
    Offline {
        device_id: String,
        device_public_key_b64: String,
        client_e2ee_key_b64: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct DirectHelloChallenge {
    nonce_b64: String,
    host_endpoint_id: String,
}

#[cfg(feature = "client")]
#[derive(Deserialize)]
#[serde(untagged)]
enum OfflineHelloResponse {
    Challenge(DirectHelloChallenge),
    Rejected(DirectHelloAck),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct DirectHelloProof {
    signature_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DirectHelloAck {
    pub ok: bool,
}

fn describe_path(addr: &TransportAddr) -> Option<PathKind> {
    match addr {
        TransportAddr::Relay(_) => Some(PathKind::IrohRelay),
        TransportAddr::Ip(addr) => Some(match addr.ip() {
            IpAddr::V6(_) => PathKind::Ipv6Direct,
            IpAddr::V4(ip)
                if ip.is_loopback() || classify_ip(ip.into()) == Some(CandidateKind::Ipv4Lan) =>
            {
                PathKind::Ipv4LanDirect
            }
            IpAddr::V4(_) => PathKind::Ipv4PublicDirect,
        }),
        _ => None,
    }
}

/// An authenticated direct stream. `endpoint` is kept so the client's
/// ephemeral probe endpoint lives as long as the link.
pub struct DirectLink {
    pub path: PathKind,
    pub conn: Connection,
    pub send: SendStream,
    pub recv: RecvStream,
    pub rtt: Duration,
    pub remote: Vec<SocketAddr>,
    _endpoint: Option<Endpoint>,
    qad_enabled: bool,
}

pub struct AuthenticatedDirectLink {
    pub device_id: String,
    pub cipher: Arc<SessionCipher>,
    pub link: DirectLink,
}

impl std::fmt::Debug for DirectLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DirectLink")
            .field("path", &self.path)
            .field("rtt", &self.rtt)
            .field("remote", &self.remote)
            .finish_non_exhaustive()
    }
}

impl DirectLink {
    pub async fn send_message(
        &mut self,
        cipher: &SessionCipher,
        message: &BridgeMessage,
    ) -> Result<(), AppError> {
        let raw = serde_json::to_vec(message)?;
        write_frame(&mut self.send, &cipher.encrypt(&raw)?).await
    }

    pub async fn recv_message(
        &mut self,
        cipher: &SessionCipher,
    ) -> Result<BridgeMessage, AppError> {
        let frame = read_frame(&mut self.recv).await?;
        Ok(serde_json::from_slice(&cipher.decrypt(&frame)?)?)
    }

    /// QUIC's own smoothed RTT on the selected path, if known.
    pub fn current_path(&self) -> PathKind {
        self.conn
            .paths()
            .iter()
            .find(|path| path.is_selected())
            .and_then(|path| describe_path(path.remote_addr()))
            .unwrap_or(self.path)
    }

    pub fn quic_rtt(&self) -> Option<Duration> {
        self.conn
            .paths()
            .iter()
            .find(|path| path.is_selected())
            .map(|path| path.rtt())
    }

    pub fn close(&self, reason: &[u8]) {
        self.conn.close(VarInt::from_u32(0), reason);
    }
}

#[cfg(feature = "client")]
fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

// ---------------------------------------------------------------------------
// Host side
// ---------------------------------------------------------------------------

#[cfg(any(feature = "host", test))]
struct HostSession {
    token: String,
    cipher: Arc<SessionCipher>,
    links: mpsc::UnboundedSender<DirectLink>,
}

/// The Host's listening endpoint plus the sessions allowed to attach to it.
#[cfg(any(feature = "host", test))]
#[derive(Clone)]
pub struct DirectHost {
    endpoint: Endpoint,
    /// Set once the WebSocket relay has named it.
    relay: Arc<Mutex<Option<RelayConfig>>>,
    sessions: Arc<Mutex<HashMap<String, HostSession>>>,
    identity: Option<BridgeIdentity>,
    devices: Option<BridgeDeviceStore>,
    offline_tx: mpsc::UnboundedSender<AuthenticatedDirectLink>,
    offline_rx: Arc<Mutex<Option<mpsc::UnboundedReceiver<AuthenticatedDirectLink>>>>,
}

#[cfg(any(feature = "host", test))]
impl DirectHost {
    pub async fn bind() -> Result<Self, AppError> {
        Self::bind_on(Some(any_v4()), Some(any_v6())).await
    }

    pub async fn bind_on(v4: Option<SocketAddr>, v6: Option<SocketAddr>) -> Result<Self, AppError> {
        let endpoint =
            bind_endpoint(SecretKey::generate(), v4, v6, Some(RelayMap::empty()), true).await?;
        let (offline_tx, offline_rx) = mpsc::unbounded_channel();
        let host = Self {
            endpoint,
            relay: Arc::default(),
            sessions: Arc::new(Mutex::new(HashMap::new())),
            identity: None,
            devices: None,
            offline_tx,
            offline_rx: Arc::new(Mutex::new(Some(offline_rx))),
        };
        let accept = host.clone();
        tokio::spawn(async move { accept.accept_loop().await });
        Ok(host)
    }

    pub async fn bind_with_identity(
        identity: BridgeIdentity,
        devices: BridgeDeviceStore,
    ) -> Result<Self, AppError> {
        let endpoint = bind_endpoint(
            identity.direct_secret_key()?,
            Some(any_v4()),
            Some(any_v6()),
            Some(RelayMap::empty()),
            true,
        )
        .await?;
        let (offline_tx, offline_rx) = mpsc::unbounded_channel();
        let host = Self {
            endpoint,
            relay: Arc::default(),
            sessions: Arc::new(Mutex::new(HashMap::new())),
            identity: Some(identity),
            devices: Some(devices),
            offline_tx,
            offline_rx: Arc::new(Mutex::new(Some(offline_rx))),
        };
        let accept = host.clone();
        tokio::spawn(async move { accept.accept_loop().await });
        Ok(host)
    }

    pub fn take_offline_links(
        &self,
    ) -> Result<mpsc::UnboundedReceiver<AuthenticatedDirectLink>, AppError> {
        self.offline_rx
            .lock()
            .map_err(|_| AppError::message("offline Bridge link lock poisoned"))?
            .take()
            .ok_or_else(|| AppError::message("offline Bridge links already subscribed"))
    }

    pub fn relay(&self) -> Option<RelayConfig> {
        self.relay_slot().clone()
    }

    fn relay_slot(&self) -> MutexGuard<'_, Option<RelayConfig>> {
        self.relay.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Switches to the iroh relay the WebSocket relay named, or to none. The
    /// Host hears the name on every reconnect; an unchanged one does nothing.
    ///
    /// iroh reads a token only when it first connects to a relay. A new token
    /// for the same relay takes effect once the Host is started again.
    pub async fn set_relay(&self, relay: Option<RelayConfig>) {
        let previous = {
            let mut current = self.relay_slot();
            if *current == relay {
                return;
            }
            std::mem::replace(&mut *current, relay.clone())
        };
        if let Some(previous) = previous {
            self.endpoint.remove_relay(&previous.url).await;
        }
        if let Some(relay) = relay {
            self.endpoint
                .insert_relay(relay.url.clone(), Arc::new(relay))
                .await;
        }
    }

    pub fn endpoint_id(&self) -> EndpointId {
        self.endpoint.id()
    }

    pub fn bound(&self) -> Vec<SocketAddr> {
        self.endpoint.bound_sockets()
    }

    pub fn candidates(&self) -> Vec<DirectCandidate> {
        self.endpoint
            .addr()
            .ip_addrs()
            .filter_map(|addr| {
                classify_ip(addr.ip()).map(|kind| DirectCandidate {
                    addr: addr.to_string(),
                    kind,
                    prefix_len: None,
                })
            })
            .collect()
    }

    /// Registers a Relay session and returns its token and the receiver for
    /// authenticated direct links (one per successfully probed path).
    pub fn register(
        &self,
        session: &str,
        cipher: Arc<SessionCipher>,
    ) -> (String, mpsc::UnboundedReceiver<DirectLink>) {
        let token = new_token();
        let (links, receiver) = mpsc::unbounded_channel();
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.insert(
                session.to_string(),
                HostSession {
                    token: token.clone(),
                    cipher,
                    links,
                },
            );
        }
        (token, receiver)
    }

    pub fn unregister(&self, session: &str) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.remove(session);
        }
    }

    pub async fn close(&self) {
        self.endpoint.close().await;
    }

    async fn accept_loop(self) {
        while let Some(incoming) = self.endpoint.accept().await {
            let host = self.clone();
            tokio::spawn(async move {
                let Ok(accepting) = incoming.accept() else {
                    return;
                };
                let Ok(conn) = accepting.await else {
                    return;
                };
                if let Ok(Err(error)) =
                    tokio::time::timeout(PROBE_DEADLINE, host.handle(conn)).await
                {
                    log::debug!("bridge direct: rejected connection: {error}");
                }
            });
        }
    }

    async fn handle(&self, conn: Connection) -> Result<(), AppError> {
        let (mut send, mut recv) = tokio::time::timeout(PROBE_DEADLINE, conn.accept_bi())
            .await
            .map_err(|_| AppError::message("Direct stream timed out"))?
            .map_err(|e| err("Direct stream failed", e))?;
        let hello: DirectHello = serde_json::from_slice(&read_frame(&mut recv).await?)?;
        if let Some(auth) = hello.auth.clone() {
            return self.handle_offline(conn, send, recv, hello, auth).await;
        }
        let entry = self.sessions.lock().ok().and_then(|mut sessions| {
            let valid = sessions.get(&hello.session).is_some_and(|session| {
                hello.v == 1 && constant_time_eq(session.token.as_bytes(), hello.token.as_bytes())
            });
            valid
                .then(|| sessions.remove(&hello.session))
                .flatten()
                .map(|session| (session.cipher, session.links))
        });
        let Some((cipher, links)) = entry else {
            let _ = write_frame(
                &mut send,
                &serde_json::to_vec(&DirectHelloAck { ok: false })?,
            )
            .await;
            conn.close(VarInt::from_u32(1), b"unauthorized");
            return Err(AppError::message("Direct hello did not match a session"));
        };
        write_frame(
            &mut send,
            &serde_json::to_vec(&DirectHelloAck { ok: true })?,
        )
        .await?;
        let mut link = DirectLink {
            path: hello.path,
            remote: Vec::new(),
            conn,
            send,
            recv,
            rtt: Duration::ZERO,
            _endpoint: None,
            qad_enabled: false,
        };
        // Answer the client's RTT probe before handing the link over.
        match tokio::time::timeout(PROBE_DEADLINE, link.recv_message(&cipher)).await {
            Ok(Ok(BridgeMessage::Ping { ts })) => {
                link.send_message(&cipher, &BridgeMessage::Pong { ts })
                    .await?;
            }
            _ => return Err(AppError::message("Direct RTT probe missing")),
        }
        link.rtt = link.quic_rtt().unwrap_or_default();
        link.path = link.current_path();
        links
            .send(link)
            .map_err(|_| AppError::message("Direct session already closed"))
    }

    async fn handle_offline(
        &self,
        conn: Connection,
        mut send: SendStream,
        mut recv: RecvStream,
        hello: DirectHello,
        auth: DirectAuth,
    ) -> Result<(), AppError> {
        let (device_id, device_public_key_b64, client_e2ee_key_b64) = match auth {
            DirectAuth::Offline {
                device_id,
                device_public_key_b64,
                client_e2ee_key_b64,
            } => (device_id, device_public_key_b64, client_e2ee_key_b64),
        };
        let rejection = serde_json::to_vec(&DirectHelloAck { ok: false })?;
        if hello.v != 1 {
            return Err(AppError::message("unsupported offline Bridge version"));
        }
        let devices = self
            .devices
            .as_ref()
            .ok_or_else(|| AppError::message("offline pairing registry unavailable"))?;
        let identity = self
            .identity
            .as_ref()
            .ok_or_else(|| AppError::message("offline Host identity unavailable"))?;
        let registered_devices = devices.list()?;
        if paired_device(&registered_devices, &device_id, &device_public_key_b64).is_none() {
            write_frame(&mut send, &rejection).await?;
            if send.finish().is_ok() {
                let _ = send.stopped().await;
            }
            conn.close(VarInt::from_u32(1), b"device is not paired");
            return Err(AppError::message("offline Bridge device is not paired"));
        }
        let client_key_bytes = URL_SAFE_NO_PAD
            .decode(&client_e2ee_key_b64)
            .map_err(|_| AppError::message("offline E2EE public key is invalid"))?;
        let client_key: [u8; 32] = client_key_bytes
            .try_into()
            .map_err(|_| AppError::message("offline E2EE public key must be 32 bytes"))?;
        let client_public = PublicKey::from(client_key);
        let mut nonce = [0_u8; 32];
        crypto_box::aead::OsRng.fill_bytes(&mut nonce);
        let challenge = DirectHelloChallenge {
            nonce_b64: URL_SAFE_NO_PAD.encode(nonce),
            host_endpoint_id: self.endpoint.id().to_string(),
        };
        write_frame(&mut send, &serde_json::to_vec(&challenge)?).await?;
        let proof: DirectHelloProof = serde_json::from_slice(&read_frame(&mut recv).await?)?;
        let signed = offline_auth_payload(
            &nonce,
            &challenge.host_endpoint_id,
            &conn.remote_id().to_string(),
            &device_id,
            &client_e2ee_key_b64,
        );
        if verify_device_challenge(&device_public_key_b64, &signed, &proof.signature_b64).is_err() {
            let _ = write_frame(&mut send, &rejection).await;
            conn.close(VarInt::from_u32(1), b"device proof failed");
            return Err(AppError::message("offline Bridge device proof failed"));
        }
        let host_secret = identity.secret_key()?;
        let cipher = Arc::new(SessionCipher::from_keys(&host_secret, &client_public));
        write_frame(
            &mut send,
            &serde_json::to_vec(&DirectHelloAck { ok: true })?,
        )
        .await?;
        let mut link = DirectLink {
            path: hello.path,
            remote: Vec::new(),
            conn,
            send,
            recv,
            rtt: Duration::ZERO,
            _endpoint: None,
            qad_enabled: false,
        };
        match tokio::time::timeout(PROBE_DEADLINE, link.recv_message(&cipher)).await {
            Ok(Ok(BridgeMessage::Ping { ts })) => {
                link.send_message(&cipher, &BridgeMessage::Pong { ts })
                    .await?;
            }
            _ => return Err(AppError::message("offline Bridge encrypted probe failed")),
        }
        link.rtt = link.quic_rtt().unwrap_or_default();
        link.path = link.current_path();
        if !devices.mark_seen(&device_id)? {
            return Err(AppError::message("offline Bridge device is not paired"));
        }
        self.offline_tx
            .send(AuthenticatedDirectLink {
                device_id,
                cipher,
                link,
            })
            .map_err(|_| AppError::message("offline Bridge Host is not accepting sessions"))
    }
}

// ---------------------------------------------------------------------------
// Client side
// ---------------------------------------------------------------------------

/// What the client learned from a `direct_offer`.
#[derive(Debug, Clone)]
pub struct OfferTarget {
    pub session: String,
    pub endpoint_id: EndpointId,
    pub token: String,
    pub relay: Option<RelayConfig>,
}

#[cfg(feature = "client")]
async fn connect_offer(
    endpoint: &Endpoint,
    offer: &OfferTarget,
    addrs: &[SocketAddr],
    cipher: &SessionCipher,
) -> Result<DirectLink, AppError> {
    let started = Instant::now();
    let addr = EndpointAddr::from_parts(
        offer.endpoint_id,
        addrs.iter().copied().map(TransportAddr::Ip).chain(
            offer
                .relay
                .iter()
                .map(|relay| TransportAddr::Relay(relay.url.clone())),
        ),
    );
    let conn = endpoint
        .connect(addr, DIRECT_ALPN)
        .await
        .map_err(|e| err("Direct connect failed", e))?;
    // TLS already proved the dialed id; check anyway so a future API change
    // cannot silently drop the pin.
    if conn.remote_id() != offer.endpoint_id {
        conn.close(VarInt::from_u32(1), b"wrong endpoint");
        return Err(AppError::message("Direct peer has the wrong endpoint id"));
    }
    let (mut send, mut recv) = conn
        .open_bi()
        .await
        .map_err(|e| err("Direct stream failed", e))?;
    let hello = DirectHello {
        v: 1,
        session: offer.session.clone(),
        token: offer.token.clone(),
        path: PathKind::IrohRelay,
        auth: None,
    };
    write_frame(&mut send, &serde_json::to_vec(&hello)?).await?;
    let ack: DirectHelloAck = serde_json::from_slice(&read_frame(&mut recv).await?)?;
    if !ack.ok {
        return Err(AppError::message("Host rejected the direct session"));
    }
    let mut link = DirectLink {
        path: PathKind::IrohRelay,
        conn,
        send,
        recv,
        rtt: Duration::ZERO,
        remote: addrs.to_vec(),
        _endpoint: Some(endpoint.clone()),
        qad_enabled: offer.relay.is_some(),
    };
    let ping_at = Instant::now();
    let ts = now_ms();
    link.send_message(cipher, &BridgeMessage::Ping { ts })
        .await?;
    match link.recv_message(cipher).await? {
        BridgeMessage::Pong { ts: echoed } if echoed == ts => {}
        _ => return Err(AppError::message("Direct RTT probe answered wrongly")),
    }
    link.rtt = ping_at.elapsed();
    link.path = link.current_path();
    log::debug!(
        "bridge direct: {:?} up in {:?}, rtt {:?}",
        link.path,
        started.elapsed(),
        link.rtt
    );
    Ok(link)
}

#[cfg(feature = "client")]
pub async fn connect_offline(
    host_endpoint_id: EndpointId,
    host_public_key_b64: &str,
    identity: &BridgeClientIdentity,
) -> Result<AuthenticatedDirectLink, AppError> {
    let endpoint = bind_endpoint(
        SecretKey::generate(),
        Some(any_v4()),
        Some(any_v6()),
        None,
        false,
    )
    .await?;
    let conn = tokio::time::timeout(
        OFFLINE_CONNECT_DEADLINE,
        endpoint.connect(EndpointAddr::new(host_endpoint_id), DIRECT_ALPN),
    )
    .await
    .map_err(|_| AppError::message("offline Bridge connect timed out"))?
    .map_err(|error| err("offline Bridge connect failed", error))?;
    if conn.remote_id() != host_endpoint_id {
        conn.close(VarInt::from_u32(1), b"wrong paired Host");
        return Err(AppError::message(
            "offline Bridge Host endpoint does not match pairing",
        ));
    }
    let client_e2ee_secret = crypto_box::SecretKey::generate(&mut crypto_box::aead::OsRng);
    let client_e2ee_key_b64 = URL_SAFE_NO_PAD.encode(client_e2ee_secret.public_key().as_bytes());
    let (mut send, mut recv) = conn
        .open_bi()
        .await
        .map_err(|error| err("offline Bridge stream failed", error))?;
    let hello = DirectHello {
        v: 1,
        session: String::new(),
        token: String::new(),
        path: PathKind::Ipv4LanDirect,
        auth: Some(DirectAuth::Offline {
            device_id: identity.device_id.clone(),
            device_public_key_b64: identity.public_key_b64.clone(),
            client_e2ee_key_b64: client_e2ee_key_b64.clone(),
        }),
    };
    write_frame(&mut send, &serde_json::to_vec(&hello)?).await?;
    let response = serde_json::from_slice(&read_frame(&mut recv).await?)?;
    let challenge = match response {
        OfflineHelloResponse::Challenge(challenge) => challenge,
        OfflineHelloResponse::Rejected(DirectHelloAck { ok: false }) => {
            return Err(AppError::message("offline Bridge device is not paired"));
        }
        OfflineHelloResponse::Rejected(_) => {
            return Err(AppError::message("offline Bridge challenge missing"));
        }
    };
    if challenge.host_endpoint_id != host_endpoint_id.to_string() {
        return Err(AppError::message(
            "offline Bridge challenge Host endpoint mismatch",
        ));
    }
    let nonce: [u8; 32] = URL_SAFE_NO_PAD
        .decode(challenge.nonce_b64)
        .map_err(|_| AppError::message("offline Bridge nonce is invalid"))?
        .try_into()
        .map_err(|_| AppError::message("offline Bridge nonce has the wrong length"))?;
    let transcript = offline_auth_payload(
        &nonce,
        &challenge.host_endpoint_id,
        &endpoint.id().to_string(),
        &identity.device_id,
        &client_e2ee_key_b64,
    );
    let proof = DirectHelloProof {
        signature_b64: identity.sign_challenge(&transcript)?,
    };
    write_frame(&mut send, &serde_json::to_vec(&proof)?).await?;
    let ack: DirectHelloAck = serde_json::from_slice(&read_frame(&mut recv).await?)?;
    if !ack.ok {
        return Err(AppError::message("offline Bridge device is not paired"));
    }
    let host_key_bytes: [u8; 32] = URL_SAFE_NO_PAD
        .decode(host_public_key_b64)
        .map_err(|_| AppError::message("paired Host E2EE key is invalid"))?
        .try_into()
        .map_err(|_| AppError::message("paired Host E2EE key has the wrong length"))?;
    let host_public = crypto_box::PublicKey::from(host_key_bytes);
    let cipher = Arc::new(SessionCipher::from_keys(&client_e2ee_secret, &host_public));
    let remote = conn
        .paths()
        .iter()
        .filter_map(|path| match path.remote_addr() {
            TransportAddr::Ip(addr) => Some(*addr),
            _ => None,
        })
        .collect();
    let mut link = DirectLink {
        path: PathKind::Ipv4LanDirect,
        remote,
        conn,
        send,
        recv,
        rtt: Duration::ZERO,
        _endpoint: Some(endpoint),
        qad_enabled: false,
    };
    let ping_at = Instant::now();
    let ts = now_ms();
    link.send_message(&cipher, &BridgeMessage::Ping { ts })
        .await?;
    if !matches!(link.recv_message(&cipher).await?, BridgeMessage::Pong { ts: echoed } if echoed == ts)
    {
        return Err(AppError::message(
            "offline Bridge encrypted handshake failed",
        ));
    }
    link.rtt = ping_at.elapsed();
    link.path = link.current_path();
    Ok(AuthenticatedDirectLink {
        device_id: identity.device_id.clone(),
        cipher,
        link,
    })
}

#[cfg(feature = "client")]
fn duration_ms(d: Duration) -> f64 {
    (d.as_secs_f64() * 1000.0 * 100.0).round() / 100.0
}

/// Opens one authenticated iroh link. iroh selects and migrates paths within it.
#[cfg(feature = "client")]
async fn probe(
    offer: &OfferTarget,
    addrs: Vec<SocketAddr>,
    cipher: &SessionCipher,
    deadline: Duration,
) -> (Option<DirectLink>, Vec<PathProbe>) {
    let started = Instant::now();
    let mut endpoint = None;
    let connect = async {
        let endpoint = endpoint.insert(
            bind_endpoint(
                SecretKey::generate(),
                Some(any_v4()),
                Some(any_v6()),
                offer
                    .relay
                    .clone()
                    .map(|relay| RelayMap::from_iter([relay])),
                false,
            )
            .await?,
        );
        connect_offer(endpoint, offer, &addrs, cipher).await
    };
    let result = match tokio::time::timeout(deadline, connect).await {
        Ok(result) => result,
        Err(_) => Err(AppError::message("Direct probe timed out")),
    };
    let report = PathProbe {
        path: result.as_ref().map_or(PathKind::Relay, |link| link.path),
        addrs: addrs.iter().map(ToString::to_string).collect(),
        ok: result.is_ok(),
        handshake_ms: Some(duration_ms(started.elapsed())),
        rtt_ms: result.as_ref().ok().map(|link| duration_ms(link.rtt)),
        error: result.as_ref().err().map(ToString::to_string),
    };
    let mut reports = vec![report];
    if let Some(endpoint) = endpoint {
        let mut watcher = endpoint.net_report();
        let network = match watcher.get() {
            None if result.is_err() => tokio::time::timeout(
                Duration::from_secs(iroh::NET_REPORT_TIMEOUT).saturating_sub(started.elapsed()),
                watcher.initialized(),
            )
            .await
            .ok(),
            network => network,
        };
        if let Some(probe) = network.as_ref().and_then(qad_failure) {
            reports.push(probe);
        }
    }
    (result.ok(), reports)
}

fn qad_failure(report: &iroh::unstable_net_report::NetReport) -> Option<PathProbe> {
    (report.global_v4.is_none() && report.global_v6.is_none()).then(|| PathProbe {
        path: PathKind::IrohRelay,
        addrs: Vec::new(),
        ok: false,
        handshake_ms: None,
        rtt_ms: None,
        error: Some("QAD returned no public mapping. Check relay DNS and direct UDP reachability (default port 7842).".to_string()),
    })
}

async fn initial_qad(endpoint: Option<Endpoint>) -> Option<PathProbe> {
    let Some(endpoint) = endpoint else {
        return std::future::pending().await;
    };
    let report = endpoint.net_report().initialized().await;
    qad_failure(&report)
}

// ---------------------------------------------------------------------------
// Sequencing (no loss across path switches)
// ---------------------------------------------------------------------------

/// Per-direction sequence state. Every application message gets a sequence
/// number and stays buffered until the peer acknowledges it; after a path
/// switch all unacknowledged messages are resent on the new path, and the
/// receiver drops duplicates and reorders gaps.
#[derive(Debug, Default)]
pub struct SeqState {
    next_seq: u64,
    unacked: VecDeque<(u64, BridgeMessage)>,
    delivered: u64,
    early: BTreeMap<u64, BridgeMessage>,
}

impl SeqState {
    pub fn new() -> Self {
        Self {
            next_seq: 1,
            ..Default::default()
        }
    }

    /// Wraps an outgoing message. Fails when too much is unacknowledged.
    pub fn wrap(&mut self, body: BridgeMessage) -> Result<BridgeMessage, AppError> {
        if self.unacked.len() >= MAX_UNACKED {
            return Err(AppError::message("Bridge send window is full"));
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        self.unacked.push_back((seq, body.clone()));
        Ok(BridgeMessage::Seq {
            seq,
            ack: self.delivered,
            body: Box::new(body),
        })
    }

    pub fn on_ack(&mut self, ack: u64) {
        while self.unacked.front().is_some_and(|(seq, _)| *seq <= ack) {
            self.unacked.pop_front();
        }
    }

    /// Accepts an incoming sequenced message; returns the messages now ready
    /// in order (possibly none for a duplicate or an early arrival).
    pub fn on_receive(&mut self, seq: u64, body: BridgeMessage) -> Vec<BridgeMessage> {
        if seq <= self.delivered {
            return Vec::new();
        }
        self.early.insert(seq, body);
        let mut ready = Vec::new();
        while let Some(body) = self.early.remove(&(self.delivered + 1)) {
            self.delivered += 1;
            ready.push(body);
        }
        ready
    }

    pub fn delivered(&self) -> u64 {
        self.delivered
    }

    pub fn unacked_len(&self) -> usize {
        self.unacked.len()
    }

    /// Everything to resend after switching paths, oldest first.
    pub fn resend(&self) -> Vec<BridgeMessage> {
        self.unacked
            .iter()
            .map(|(seq, body)| BridgeMessage::Seq {
                seq: *seq,
                ack: self.delivered,
                body: Box::new(body.clone()),
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Dual-path session: Relay (always) + optional direct link
// ---------------------------------------------------------------------------

/// Write half of an attached direct link. The read half runs in its own task
/// and feeds an mpsc channel, so reads stay cancel-safe inside `select!`.
pub struct DirectChannel {
    pub path: PathKind,
    pub rtt: Duration,
    conn: Connection,
    send: SendStream,
    _endpoint: Option<Endpoint>,
}

pub type DirectInbox = mpsc::Receiver<Result<BridgeMessage, AppError>>;

impl DirectLink {
    pub fn into_channel(self, cipher: Arc<SessionCipher>) -> (DirectChannel, DirectInbox) {
        let DirectLink {
            path,
            conn,
            send,
            mut recv,
            rtt,
            _endpoint,
            qad_enabled,
            ..
        } = self;
        let (tx, rx) = mpsc::channel(64);
        let path_conn = conn.clone();
        let qad_endpoint = _endpoint.clone().filter(|_| qad_enabled);
        tokio::spawn(async move {
            let mut paths = path_conn.paths_stream();
            let qad = initial_qad(qad_endpoint);
            tokio::pin!(qad);
            let mut qad_pending = true;
            let mut qad_probe = None;
            let mut selected_path = (path, Some(duration_as_millis(rtt)));
            loop {
                let frame = read_frame(&mut recv);
                tokio::pin!(frame);
                let result = loop {
                    tokio::select! {
                        _ = tx.closed() => return,
                        result = &mut frame => break result,
                        report = &mut qad, if qad_pending => {
                            qad_pending = false;
                            if report.is_none() { continue; }
                            qad_probe = report;
                            let update = BridgeMessage::PathUpdate {
                                path: selected_path.0,
                                rtt_ms: selected_path.1,
                                probes: qad_probe.clone().into_iter().collect(),
                            };
                            if tx.send(Ok(update)).await.is_err() { return; }
                        }
                        paths = paths.next() => {
                            let Some(paths) = paths else { return; };
                            if let Some(selected) = paths.iter().find(|path| path.is_selected()) {
                                let Some(path) = describe_path(selected.remote_addr()) else { continue; };
                                selected_path = (path, Some(duration_as_millis(selected.rtt())));
                                let update = BridgeMessage::PathUpdate {
                                    path,
                                    rtt_ms: selected_path.1,
                                    probes: qad_probe.clone().into_iter().collect(),
                                };
                                if tx.send(Ok(update)).await.is_err() { return; }
                            }
                        }
                    }
                };
                let result = result.and_then(|frame| {
                    cipher
                        .decrypt(&frame)
                        .and_then(|raw| serde_json::from_slice(&raw).map_err(AppError::from))
                });
                let failed = result.is_err();
                if tx.send(result).await.is_err() || failed {
                    return;
                }
            }
        });
        (
            DirectChannel {
                path,
                rtt,
                conn,
                send,
                _endpoint,
            },
            rx,
        )
    }
}

fn duration_as_millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

impl DirectChannel {
    pub async fn send(
        &mut self,
        cipher: &SessionCipher,
        message: &BridgeMessage,
    ) -> Result<(), AppError> {
        let raw = serde_json::to_vec(message)?;
        write_frame(&mut self.send, &cipher.encrypt(&raw)?).await
    }

    pub fn close(&self, reason: &[u8]) {
        self.conn.close(VarInt::from_u32(0), reason);
    }
}

impl Drop for DirectChannel {
    fn drop(&mut self) {
        self.close(b"session closed");
    }
}

/// Sends one encrypted Bridge frame on the Relay WebSocket.
pub async fn relay_send(
    relay: &mut super::RelaySocket,
    cipher: &SessionCipher,
    message: &BridgeMessage,
) -> Result<(), AppError> {
    super::send_binary(relay, cipher.encrypt(&serde_json::to_vec(message)?)?).await
}

/// Per-connection path state shared by Host and client: sequencing, the
/// optional direct link, and Relay fallback. Control messages (handshake,
/// pairing, `direct_*`, ping) always go on the Relay; application traffic
/// (`rpc`, `rpc_result`, `event`) goes on the direct link when one is attached
/// and is sequenced once both peers advertised `direct-v1`.
pub struct DualPath {
    pub sequenced: bool,
    seq: SeqState,
    direct: Option<DirectChannel>,
    inbox: Option<DirectInbox>,
}

impl Default for DualPath {
    fn default() -> Self {
        Self::new()
    }
}

impl DualPath {
    pub fn new() -> Self {
        Self {
            sequenced: false,
            seq: SeqState::new(),
            direct: None,
            inbox: None,
        }
    }

    pub fn path(&self) -> PathKind {
        self.direct.as_ref().map_or(PathKind::Relay, |d| d.path)
    }

    pub fn direct_rtt(&self) -> Option<Duration> {
        self.direct.as_ref().map(|d| d.rtt)
    }

    /// Sends an application message on the best path, sequencing it when
    /// negotiated. A failed direct write falls back to the Relay and resends
    /// everything unacknowledged there, so nothing is lost.
    pub async fn send(
        &mut self,
        relay: &mut super::RelaySocket,
        cipher: &SessionCipher,
        message: BridgeMessage,
    ) -> Result<(), AppError> {
        let wire = if self.sequenced && message.is_sequenced_kind() {
            self.seq.wrap(message)?
        } else {
            message
        };
        self.send_wire(relay, cipher, &wire).await
    }

    async fn send_wire(
        &mut self,
        relay: &mut super::RelaySocket,
        cipher: &SessionCipher,
        wire: &BridgeMessage,
    ) -> Result<(), AppError> {
        if let Some(direct) = self.direct.as_mut() {
            match direct.send(cipher, wire).await {
                Ok(()) => return Ok(()),
                Err(error) => {
                    log::debug!("bridge direct: write failed ({error}); falling back to Relay");
                    // `detach` resends every unacked Seq, including `wire`.
                    self.detach(relay, cipher).await?;
                    if matches!(wire, BridgeMessage::Seq { .. }) {
                        return Ok(());
                    }
                }
            }
        }
        relay_send(relay, cipher, wire).await
    }

    /// Switches application traffic to a new direct link and resends the
    /// unacknowledged backlog on it.
    pub async fn attach(
        &mut self,
        relay: &mut super::RelaySocket,
        cipher: &SessionCipher,
        channel: DirectChannel,
        inbox: DirectInbox,
    ) -> Result<(), AppError> {
        if let Some(old) = self.direct.take() {
            old.close(b"replaced");
        }
        self.direct = Some(channel);
        self.inbox = Some(inbox);
        for message in self.seq.resend() {
            self.send_wire(relay, cipher, &message).await?;
        }
        Ok(())
    }

    /// Drops the direct link (lost or replaced) and resends the
    /// unacknowledged backlog on the Relay.
    pub async fn detach(
        &mut self,
        relay: &mut super::RelaySocket,
        cipher: &SessionCipher,
    ) -> Result<(), AppError> {
        if let Some(old) = self.direct.take() {
            old.close(b"lost");
        }
        self.inbox = None;
        for message in self.seq.resend() {
            relay_send(relay, cipher, &message).await?;
        }
        Ok(())
    }

    pub fn close(&mut self) {
        if let Some(old) = self.direct.take() {
            old.close(b"session closed");
        }
        self.inbox = None;
    }

    /// Cancel-safe: next message from the direct link; pends forever while
    /// no link is attached.
    pub async fn recv_direct(&mut self) -> Result<BridgeMessage, AppError> {
        match self.inbox.as_mut() {
            Some(inbox) => inbox
                .recv()
                .await
                .unwrap_or_else(|| Err(AppError::message("Direct link closed"))),
            None => std::future::pending().await,
        }
    }

    /// Unwraps `seq` / `ack`. Returns the messages to handle, in order, and
    /// whether an acknowledgement should be sent.
    pub fn on_incoming(&mut self, message: BridgeMessage) -> (Vec<BridgeMessage>, bool) {
        match message {
            BridgeMessage::Seq { seq, ack, body } => {
                self.seq.on_ack(ack);
                (self.seq.on_receive(seq, *body), true)
            }
            BridgeMessage::Ack { ack } => {
                self.seq.on_ack(ack);
                (Vec::new(), false)
            }
            other => (vec![other], false),
        }
    }

    pub async fn send_ack(
        &mut self,
        relay: &mut super::RelaySocket,
        cipher: &SessionCipher,
    ) -> Result<(), AppError> {
        let ack = BridgeMessage::Ack {
            ack: self.seq.delivered(),
        };
        self.send_wire(relay, cipher, &ack).await
    }
}

/// Client-side retry schedule while stuck on the Relay: 5s, 15s, 45s, then
/// every 120s. Network changes and app resume reset it.
#[cfg(feature = "client")]
pub fn retry_delay(attempt: u32) -> Duration {
    match attempt {
        0 => Duration::from_secs(30),
        1 => Duration::from_secs(120),
        _ => Duration::from_secs(600),
    }
}

/// Client: plans and runs one probe round for a `direct_offer`.
#[cfg(feature = "client")]
pub async fn probe_offer(
    offer: OfferTarget,
    remote: Vec<DirectCandidate>,
    cipher: Arc<SessionCipher>,
) -> (OfferTarget, Option<DirectLink>, Vec<PathProbe>) {
    let addrs = remote
        .into_iter()
        .filter_map(|candidate| candidate.addr.parse().ok())
        .collect();
    let (link, probes) = probe(&offer, addrs, &cipher, PROBE_DEADLINE).await;
    (offer, link, probes)
}
