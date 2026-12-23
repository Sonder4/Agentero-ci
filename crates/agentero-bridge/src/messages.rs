use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Plaintext messages permitted on a Relay data channel before encryption.
/// After `E2eeReady`, every application message must be a binary encrypted frame.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum E2eeHandshake {
    E2eeHello { key: String },
    E2eeReady,
}

impl E2eeHandshake {
    pub fn hello(public_key: &[u8; 32]) -> Self {
        // Relay validates handshake keys as canonical padded Base64.
        Self::E2eeHello {
            key: STANDARD.encode(public_key),
        }
    }
}

/// Relay control messages are not application requests. They only instruct the
/// Host to open or close a data channel for a Relay-provided connection ID.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RelayControlMessage {
    Sync {
        #[serde(rename = "connectionIds")]
        connection_ids: Vec<String>,
        /// The iroh relay run next to this one, if there is one.
        #[serde(
            default,
            rename = "directRelay",
            skip_serializing_if = "Option::is_none"
        )]
        direct_relay: Option<DirectRelay>,
    },
    Connected {
        #[serde(rename = "connectionId")]
        connection_id: String,
    },
    Disconnected {
        #[serde(rename = "connectionId")]
        connection_id: String,
    },
    Pong {
        ts: Option<i64>,
    },
}

/// An iroh relay for direct links and the token it asks for. The WebSocket
/// relay tells it to a Host that presented the access key.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DirectRelay {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<SecretString>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RpcError {
    pub code: String,
    pub message: String,
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for RpcError {}

impl From<agentero_core::error::AppError> for RpcError {
    fn from(error: agentero_core::error::AppError) -> Self {
        use agentero_core::error::AppError;
        use std::io::ErrorKind;

        let code = match &error {
            AppError::Io(error) if error.kind() == ErrorKind::NotFound => "bridge_not_found",
            AppError::Io(error) if error.kind() == ErrorKind::PermissionDenied => {
                "bridge_permission_denied"
            }
            _ => error.code(),
        };
        Self {
            code: code.to_string(),
            message: error.to_string(),
        }
    }
}

pub const CAPABILITY_DIRECT_V1: &str = "iroh-direct-v1";

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(transparent)]
pub struct SecretString(pub String);

impl std::fmt::Debug for SecretString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretString(<redacted>)")
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum CandidateKind {
    Ipv6Global,
    Ipv4Lan,
    Ipv4Public,
    RelayObserved,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DirectCandidate {
    pub addr: String,
    pub kind: CandidateKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix_len: Option<u8>,
}

/// Encrypted Bridge application protocol. The message names deliberately stay
/// small and transport-neutral so an iOS app can use the same Rust type through
/// Tauri commands while the desktop Host dispatches to its domain functions.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BridgeMessage {
    Hello {
        device_id: String,
        protocol_version: u8,
        app_version: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        capabilities: Vec<String>,
    },
    ServerInfo {
        server_id: String,
        host_name: String,
        app_version: String,
        vault_name: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        capabilities: Vec<String>,
    },
    PairRequest {
        request_id: String,
        device_id: String,
        device_name: String,
        device_public_key_b64: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        capabilities: Vec<String>,
    },
    PairPending {
        request_id: String,
        verification_code: String,
    },
    PairOk {
        request_id: String,
    },
    PairDenied {
        request_id: String,
        reason: String,
        /// Stable code the client localizes by (`pairing_declined`, ...).
        /// Older Hosts omit it, and older clients ignore it. A Host also
        /// answers the `hello` of a device it does not know (or revoked) with
        /// `unauthorized` and an empty `request_id`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
    },
    DeviceChallenge {
        nonce_b64: String,
    },
    DeviceProof {
        signature_b64: String,
    },
    Ping {
        ts: i64,
    },
    Pong {
        ts: i64,
    },
    Rpc {
        id: String,
        method: String,
        params: Value,
    },
    DirectOffer {
        session: String,
        endpoint_id: String,
        token: SecretString,
        /// Empty when the Host has no iroh relay. Always sent: older devices
        /// cannot read an offer without it.
        relay_url: String,
        /// Token for `relay_url`. Older devices ignore it; that relay then
        /// refuses them and they use another path.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        relay_token: Option<SecretString>,
        candidates: Vec<DirectCandidate>,
    },
    DirectAnswer {
        session: String,
        endpoint_id: String,
        candidates: Vec<DirectCandidate>,
    },
    DirectResult {
        session: String,
        path: PathKind,
        probes: Vec<PathProbe>,
    },
    DirectRetry {
        reason: String,
    },
    PathUpdate {
        path: PathKind,
        rtt_ms: Option<f64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        probes: Vec<PathProbe>,
    },
    Seq {
        seq: u64,
        ack: u64,
        body: Box<BridgeMessage>,
    },
    Ack {
        ack: u64,
    },
    RpcResult {
        id: String,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        data: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<RpcError>,
    },
    Event {
        name: String,
        payload: Value,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum PathKind {
    Ipv6Direct,
    Ipv4LanDirect,
    Ipv4PublicDirect,
    IrohRelay,
    Relay,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PathProbe {
    pub path: PathKind,
    pub addrs: Vec<String>,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handshake_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rtt_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl BridgeMessage {
    pub fn is_sequenced_kind(&self) -> bool {
        matches!(
            self,
            Self::Rpc { .. } | Self::RpcResult { .. } | Self::Event { .. }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handshake_key_uses_standard_padded_base64() {
        assert_eq!(
            serde_json::to_value(E2eeHandshake::hello(&[251; 32])).unwrap(),
            serde_json::json!({
                "type": "e2ee_hello",
                "key": "+/v7+/v7+/v7+/v7+/v7+/v7+/v7+/v7+/v7+/v7+/s="
            })
        );
    }

    #[test]
    fn relay_control_message_uses_the_v2_wire_fields() {
        let message: RelayControlMessage =
            serde_json::from_str(r#"{"type":"connected","connectionId":"clt_123"}"#)
                .expect("parse Relay control message");
        assert_eq!(
            message,
            RelayControlMessage::Connected {
                connection_id: "clt_123".to_string()
            }
        );
    }

    #[test]
    fn rpc_result_omits_empty_optional_payloads() {
        let message = BridgeMessage::RpcResult {
            id: "req_1".to_string(),
            ok: true,
            data: None,
            error: None,
        };
        assert_eq!(
            serde_json::to_value(message).expect("serialize message"),
            serde_json::json!({"type":"rpc_result","id":"req_1","ok":true})
        );
    }
}
