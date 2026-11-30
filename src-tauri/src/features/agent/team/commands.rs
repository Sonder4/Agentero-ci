use std::sync::Arc;
use tauri::State;

use crate::core::webview::AppWebview;

use crate::core::error::{map_err, ApiResult};
use crate::features::agent::team::models::{TeamAction, TeamReportBatch, TeamSnapshot};
use crate::features::agent::team::TeamService;

#[tauri::command]
#[specta::specta]
pub fn agent_team_open(
    window: AppWebview,
    service: State<'_, Arc<TeamService>>,
    vault_path: String,
    team_id: String,
) -> ApiResult<TeamSnapshot> {
    match service.open(window.label(), &vault_path, &team_id) {
        Ok(snapshot) => ApiResult::ok(snapshot),
        Err(error) => map_err(error),
    }
}

#[tauri::command]
#[specta::specta]
pub fn agent_team_action(
    window: AppWebview,
    service: State<'_, Arc<TeamService>>,
    team_id: String,
    action: TeamAction,
) -> ApiResult<TeamSnapshot> {
    use tauri::Manager;
    match service
        .inner()
        .action(window.app_handle(), &team_id, window.label(), action)
    {
        Ok(snapshot) => ApiResult::ok(snapshot),
        Err(error) => map_err(error),
    }
}

#[tauri::command]
#[specta::specta]
pub fn agent_team_claim_reports(
    window: AppWebview,
    service: State<'_, Arc<TeamService>>,
    team_id: String,
) -> ApiResult<Option<TeamReportBatch>> {
    match service.claim_reports(&team_id, window.label()) {
        Ok(batch) => ApiResult::ok(batch),
        Err(error) => map_err(error),
    }
}

#[tauri::command]
#[specta::specta]
pub fn agent_team_finish_reports(
    window: AppWebview,
    service: State<'_, Arc<TeamService>>,
    team_id: String,
    batch_id: String,
    accepted: bool,
) -> ApiResult<()> {
    use tauri::Manager;
    match service.finish_reports(
        window.app_handle(),
        &team_id,
        window.label(),
        &batch_id,
        accepted,
    ) {
        Ok(()) => ApiResult::ok(()),
        Err(error) => map_err(error),
    }
}
