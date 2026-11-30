//! Tauri side of the remote Bridge.
//!
//! Protocol primitives (identity and device stores, pairing messages, E2EE,
//! Relay transport, QR offers, direct links) live in the `agentero_bridge`
//! crate and are re-exported here. This module runs the desktop Host
//! (`host`: Relay and direct sessions, RPC dispatch, revocation), the Vault
//! RPC services it serves (`workspace`, `tablet_rpc`), the desktop commands,
//! and the mobile client glue used on iOS and Android.

#[cfg(any(target_os = "ios", target_os = "android"))]
mod client;
#[cfg(any(target_os = "ios", target_os = "android"))]
use agentero_bridge::{BridgeClientController, BridgeClientStatus};
#[cfg(any(target_os = "ios", target_os = "android"))]
pub(crate) use client::install_client;
#[cfg(any(target_os = "ios", target_os = "android"))]
pub mod client_commands;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub mod commands;
mod host;
mod operations;
mod tablet_rpc;
mod workspace;

pub use agentero_bridge::{
    connect_relay, next_frame, send_binary, send_text, validate_device_public_key,
    verify_device_challenge, BridgeClientIdentity, BridgeClientIdentityStore, BridgeClientProfile,
    BridgeClientProfileStore, BridgeDevice, BridgeDeviceStore, BridgeIdentity, BridgeIdentityStore,
    BridgeMessage, BridgeOffer, E2eeHandshake, RelayControlMessage, RelayEndpoint, RelayFrame,
    RelayOffer, RelaySocket, RpcError, SessionCipher, DEFAULT_RELAY_ENDPOINT,
};
use agentero_bridge::{direct, messages};
pub use host::{BridgeController, BridgeStatus, PairingRequest};
