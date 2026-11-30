//! Remote Bridge protocol primitives shared by the desktop Host and iOS client.
//!
//! The Relay only routes opaque WebSocket frames. This module owns the durable
//! Host identity, pairing registry, and QR offer wire format; transport and RPC
//! execution are layered on top in sibling modules.

#[cfg(any(target_os = "ios", target_os = "android"))]
mod client;
#[cfg(any(target_os = "ios", target_os = "android"))]
pub mod client_commands;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub mod commands;
mod crypto;
mod host;
mod identity;
mod messages;
mod protocol;
mod relay;

#[cfg(any(target_os = "ios", target_os = "android"))]
pub use client::{BridgeClientController, BridgeClientStatus};
pub use crypto::SessionCipher;
pub use host::{BridgeController, BridgeStatus, PairingRequest};
pub use identity::{
    validate_device_public_key, verify_device_challenge, BridgeClientIdentity,
    BridgeClientIdentityStore, BridgeClientProfile, BridgeClientProfileStore, BridgeDevice,
    BridgeDeviceStore, BridgeIdentity, BridgeIdentityStore,
};
pub use messages::{BridgeMessage, E2eeHandshake, RelayControlMessage, RpcError};
pub use protocol::{
    BridgeOffer, RelayEndpoint, RelayOffer, DEFAULT_RELAY_ENDPOINT, RELAY_PROTOCOL_VERSION,
};
pub use relay::{connect_relay, next_frame, send_binary, send_text, RelayFrame, RelaySocket};
