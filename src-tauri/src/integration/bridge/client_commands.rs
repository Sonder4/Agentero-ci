use super::{BridgeClientController, BridgeClientStatus};
use crate::core::error::{map_err, ApiResult, AppError, ErrorBody};
use serde::Deserialize;
use serde_json::Value;
use tauri::{AppHandle, State};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeConnectArgs {
    pub offer_url: String,
    pub device_name: String,
}

/// Async so the client loop is spawned inside the Tokio runtime; sync commands run on the Android JavaBridge thread.
#[tauri::command]
pub async fn bridge_connect(
    _app: AppHandle,
    controller: State<'_, BridgeClientController>,
    args: BridgeConnectArgs,
) -> Result<ApiResult<BridgeClientStatus>, String> {
    Ok(match controller.connect(args.offer_url, args.device_name) {
        Ok(status) => ApiResult::ok(status),
        Err(error) => map_err(error),
    })
}

#[tauri::command]
pub async fn bridge_resume(
    _app: AppHandle,
    controller: State<'_, BridgeClientController>,
) -> Result<ApiResult<BridgeClientStatus>, String> {
    Ok(match controller.resume() {
        Ok(status) => ApiResult::ok(status),
        Err(error) => map_err(error),
    })
}

/// Async like connect and resume: it waits for their lock, and a sync
/// command would wait on the Android JavaBridge thread.
#[tauri::command]
pub async fn bridge_disconnect(
    controller: State<'_, BridgeClientController>,
) -> Result<ApiResult<()>, String> {
    Ok(match controller.disconnect() {
        Ok(()) => ApiResult::ok(()),
        Err(error) => map_err(error),
    })
}

#[tauri::command]
pub fn bridge_status(
    controller: State<'_, BridgeClientController>,
) -> ApiResult<BridgeClientStatus> {
    match controller.status() {
        Ok(status) => ApiResult::ok(status),
        Err(error) => map_err(error),
    }
}

#[tauri::command]
pub async fn bridge_rpc(
    controller: State<'_, BridgeClientController>,
    method: String,
    params: Value,
) -> Result<ApiResult<Value>, String> {
    if method.trim().is_empty() {
        return Ok(map_err(AppError::message("Bridge RPC method is required")));
    }
    match controller.rpc(method, params).await {
        Ok(data) => Ok(ApiResult::ok(data)),
        Err(error) => Ok(ApiResult {
            ok: false,
            data: None,
            error: Some(ErrorBody {
                code: error.code,
                message: error.message,
                details: None,
            }),
        }),
    }
}
