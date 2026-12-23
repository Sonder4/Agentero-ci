//! Device identity, pairing, and transport for Agentero's desktop and mobile Bridge.

#[cfg(feature = "client")]
pub mod client;

pub mod crypto;
#[cfg(any(feature = "client", feature = "host"))]
pub mod direct;
#[cfg(any(feature = "client", feature = "host"))]
mod direct_network;
pub mod identity;
pub mod messages;
pub mod protocol;
pub mod relay;

pub use agentero_core::error::AppError;
#[cfg(feature = "client")]
pub use client::{BridgeClientController, BridgeClientEvent, BridgeClientStatus};
pub use crypto::SessionCipher;
#[cfg(all(any(feature = "client", feature = "host"), any(feature = "host", test)))]
pub use direct::DirectHost;
#[cfg(any(feature = "client", feature = "host"))]
pub use direct::{relay_config, DirectLink, DualPath, OfferTarget, SeqState};
pub use identity::{
    validate_device_public_key, verify_device_challenge, BridgeClientIdentity,
    BridgeClientIdentityStore, BridgeClientProfile, BridgeClientProfileStore, BridgeDevice,
    BridgeDeviceStore, BridgeIdentity, BridgeIdentityStore,
};
pub use messages::{BridgeMessage, E2eeHandshake, RelayControlMessage, RpcError};
pub use messages::{
    DirectCandidate, DirectRelay, PathKind, PathProbe, SecretString, CAPABILITY_DIRECT_V1,
};
pub use protocol::{BridgeOffer, RelayEndpoint, RelayOffer, RELAY_PROTOCOL_VERSION};
pub use relay::{
    connect_relay, next_frame, send_binary, send_text, RelayFrame, RelaySocket, RELAY_UNAUTHORIZED,
};
