//! Tauri adapter for the mobile Bridge client and its mobile event surface.

use agentero_bridge::{BridgeClientController, BridgeClientEvent};
use serde_json::json;
use tauri::{Emitter, Manager};
use tokio::sync::broadcast;

pub(crate) fn install_client(app: &mut tauri::App) -> tauri::Result<()> {
    #[cfg(target_os = "android")]
    let storage = app.path().app_config_dir()?.join("bridge");
    #[cfg(target_os = "ios")]
    let storage = crate::core::paths::bridge_config_dir();
    let (events, mut receiver) = broadcast::channel(128);
    app.manage(BridgeClientController::new(storage, events));
    let handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let event = match receiver.recv().await {
                Ok(event) => event,
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => break,
            };
            let _ = match event {
                BridgeClientEvent::Status(status) => handle.emit("bridge:status", status),
                BridgeClientEvent::PairPending {
                    request_id,
                    verification_code,
                } => handle.emit(
                    "bridge:pair-pending",
                    json!({"requestId": request_id, "verificationCode": verification_code}),
                ),
                BridgeClientEvent::Progress(phase) => handle.emit("bridge:progress", phase),
                BridgeClientEvent::Path {
                    path,
                    rtt_ms,
                    probes,
                } => handle.emit(
                    "bridge:path",
                    json!({"path": path, "rttMs": rtt_ms, "probes": probes}),
                ),
                BridgeClientEvent::AgentEvent { name, payload } => {
                    handle.emit(&format!("bridge:event:{name}"), payload)
                }
            };
        }
    });
    Ok(())
}
