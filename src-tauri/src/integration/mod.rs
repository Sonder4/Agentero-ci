//! External integrations: bridge, connector, MCP, remote vault, cloud sync.
//! These depend on the desktop runtime and are not available to the headless CLI.

#[cfg(feature = "desktop")]
pub mod bridge;
#[cfg(feature = "desktop")]
pub mod connector;
#[cfg(feature = "desktop")]
pub mod context_mcp;
#[cfg(all(
    feature = "desktop",
    not(any(target_os = "ios", target_os = "android"))
))]
pub mod delegate_mcp;
#[cfg(feature = "desktop")]
pub mod forge;
#[cfg(feature = "desktop")]
pub mod mcp;
#[cfg(feature = "desktop")]
pub mod remote;
#[cfg(feature = "desktop")]
pub mod sync;
#[cfg(feature = "desktop")]
pub mod team_mcp;

#[cfg(all(
    feature = "desktop",
    not(any(target_os = "ios", target_os = "android"))
))]
pub mod plugins;

#[cfg(feature = "desktop")]
pub mod word;
