//! Native library for iOS and Android. Everything, including the
//! `tauri::mobile_entry_point`, lives in the `agentero` crate; linking it here
//! exports its symbols. Empty on desktop.

#[cfg(any(target_os = "android", target_os = "ios"))]
pub use app::run;
