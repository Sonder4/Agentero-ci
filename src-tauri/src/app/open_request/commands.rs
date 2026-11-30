use crate::core::error::ApiResult;

use super::{PendingDesktopActions, PendingUiRequest, PendingVaultOpen, UiRequestPayload};

/// Take the pending open path (startup race: frontend ready after Host queued).
#[tauri::command]
#[specta::specta]
pub fn vault_open_take_pending(
    state: tauri::State<'_, PendingVaultOpen>,
) -> ApiResult<Option<String>> {
    ApiResult::ok(state.take())
}

/// Take the pending UI action request (startup race for `ui:request`).
#[tauri::command]
#[specta::specta]
pub fn ui_request_take_pending(
    state: tauri::State<'_, PendingUiRequest>,
) -> ApiResult<Option<UiRequestPayload>> {
    ApiResult::ok(state.take())
}

#[tauri::command]
#[specta::specta]
pub fn ui_action_complete(id: String, response: String) -> Result<(), String> {
    super::write_local_ui_response(&id, &response).map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub fn ui_action_take_pending(
    caller: tauri::Webview,
    state: tauri::State<'_, PendingDesktopActions>,
) -> Vec<UiRequestPayload> {
    let mut requests = state.take(caller.label());
    requests.retain(|request| {
        if request.action != super::UI_ACTION_PDF_EXPORT {
            return true;
        }
        let Some(id) = request.reference.as_deref() else {
            return false;
        };
        match super::accept_local_pdf_export(id) {
            Ok(()) => {
                log::info!(target: "agentero::op", "ui_action accepted id={id} action=pdf-export window={}", caller.label());
                true
            }
            Err(error) => {
                log::warn!(target: "agentero::op", "ui_action accept failed id={id} action=pdf-export error={error}");
                false
            }
        }
    });
    requests
}
