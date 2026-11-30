//! Android tablet Vault storage (Documents/Agentero shared Vaults, SAF
//! import, private -> shared copy). The native side is
//! `gen/android/.../VaultStoragePlugin.kt`; Rust core keeps using plain
//! paths, so these commands only allocate directories and copy files.
//!
//! Errors reach the web layer as `{ code, message }` with the plugin's stable
//! codes (CANCELLED, PERMISSION_DENIED, PERMISSION_REVOKED, ...).

use serde_json::{json, Value};
use tauri::plugin::mobile::PluginInvokeError;
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{Manager, State, Wry};

pub(super) fn init() -> TauriPlugin<Wry> {
    Builder::new("agentero-android-storage")
        .setup(|app, api| {
            let plugin =
                api.register_android_plugin("com.poco_ai.agentero", "VaultStoragePlugin")?;
            app.manage(VaultStorage { plugin });
            Ok(())
        })
        .build()
}

pub(super) struct VaultStorage {
    plugin: PluginHandle<Wry>,
}

fn storage_error(error: PluginInvokeError) -> Value {
    match error {
        PluginInvokeError::InvokeRejected(response) => json!({
            "code": response.code.unwrap_or_else(|| "UNKNOWN".into()),
            "message": response.message.unwrap_or_default(),
        }),
        other => json!({ "code": "UNKNOWN", "message": other.to_string() }),
    }
}

async fn run(storage: &VaultStorage, command: &str, args: Value) -> Result<Value, Value> {
    storage
        .plugin
        .run_mobile_plugin_async::<Value>(command, args)
        .await
        .map_err(storage_error)
}

/// Copies a picker-granted Android document into a caller-owned cache directory.
pub(crate) async fn stage_pdf(
    app: &tauri::AppHandle,
    uri: &str,
    directory: &std::path::Path,
) -> Result<String, crate::core::error::AppError> {
    use crate::core::error::AppError;

    let storage = app.state::<VaultStorage>();
    let result = run(
        &storage,
        "stagePdf",
        json!({ "uri": uri, "directory": directory }),
    )
    .await
    .map_err(|_| AppError::domain("pdf_stage_failed", "Could not read the selected PDF"))?;
    let name = result["name"]
        .as_str()
        .filter(|name| !name.is_empty() && !name.contains(['/', '\\']))
        .ok_or_else(|| AppError::domain("pdf_stage_failed", "Could not stage the selected PDF"))?;
    Ok(name.to_owned())
}

#[tauri::command]
pub(super) async fn android_storage_info(storage: State<'_, VaultStorage>) -> Result<Value, Value> {
    run(&storage, "storageInfo", json!({})).await
}

#[tauri::command]
pub(super) async fn android_storage_request_permission(
    storage: State<'_, VaultStorage>,
) -> Result<Value, Value> {
    run(&storage, "requestLegacyPermission", json!({})).await
}

#[tauri::command]
pub(super) async fn android_storage_open_settings(
    storage: State<'_, VaultStorage>,
) -> Result<Value, Value> {
    run(&storage, "openAppSettings", json!({})).await
}

#[tauri::command]
pub(super) async fn android_storage_ensure_shared_dir(
    storage: State<'_, VaultStorage>,
    name: Option<String>,
) -> Result<Value, Value> {
    run(
        &storage,
        "ensureSharedDir",
        json!({ "name": name.unwrap_or_default() }),
    )
    .await
}

#[tauri::command]
pub(super) async fn android_storage_pick_tree(
    storage: State<'_, VaultStorage>,
) -> Result<Value, Value> {
    run(&storage, "pickTree", json!({})).await
}

#[tauri::command]
pub(super) async fn android_storage_import_tree(
    storage: State<'_, VaultStorage>,
    uri: String,
    name: Option<String>,
) -> Result<Value, Value> {
    run(
        &storage,
        "importTree",
        json!({ "uri": uri, "name": name.unwrap_or_default() }),
    )
    .await
}

#[tauri::command]
pub(super) async fn android_storage_copy_to_shared(
    storage: State<'_, VaultStorage>,
    source: String,
    name: Option<String>,
) -> Result<Value, Value> {
    run(
        &storage,
        "copyToShared",
        json!({ "source": source, "name": name.unwrap_or_default() }),
    )
    .await
}

#[tauri::command]
pub(super) async fn android_storage_delete_private(
    storage: State<'_, VaultStorage>,
    path: String,
) -> Result<Value, Value> {
    run(&storage, "deletePrivateDir", json!({ "path": path })).await
}

#[tauri::command]
pub(super) async fn android_storage_probe(
    storage: State<'_, VaultStorage>,
) -> Result<Value, Value> {
    run(&storage, "probeShared", json!({})).await
}
