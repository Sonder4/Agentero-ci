use super::models::{ReviewDecision, ReviewSnapshot};
use super::ReviewService;
use crate::core::error::{map_err, ApiResult};
use std::sync::Arc;
use tauri::{Manager, State};

use crate::core::webview::AppWebview;

fn reply<T: serde::Serialize>(result: Result<T, crate::core::error::AppError>) -> ApiResult<T> {
    match result {
        Ok(value) => ApiResult::ok(value),
        Err(error) => map_err(error),
    }
}

/// Copy the project that owns `texPath` and start reviewing that file.
#[tauri::command]
#[specta::specta]
pub async fn writing_review_start(
    window: AppWebview,
    vault_path: String,
    tex_path: String,
) -> ApiResult<ReviewSnapshot> {
    let service = window.state::<Arc<ReviewService>>().inner().clone();
    let label = window.label().to_string();
    crate::core::blocking::run_blocking(move || {
        reply(service.start(&label, &vault_path, &tex_path))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub fn writing_review_get(
    window: AppWebview,
    service: State<'_, Arc<ReviewService>>,
    task_id: String,
) -> ApiResult<ReviewSnapshot> {
    reply(service.get(window.label(), &task_id))
}

#[tauri::command]
#[specta::specta]
pub fn writing_review_decide(
    window: AppWebview,
    service: State<'_, Arc<ReviewService>>,
    task_id: String,
    round: u32,
    hunk_id: String,
    decision: ReviewDecision,
) -> ApiResult<ReviewSnapshot> {
    reply(service.decide(
        window.app_handle(),
        window.label(),
        &task_id,
        round,
        &hunk_id,
        decision,
    ))
}

/// Write the accepted hunks to the Vault file. The caller saves open editors first.
#[tauri::command]
#[specta::specta]
pub fn writing_review_apply(
    window: AppWebview,
    service: State<'_, Arc<ReviewService>>,
    task_id: String,
    round: u32,
    base_revision: String,
) -> ApiResult<ReviewSnapshot> {
    reply(service.apply(
        window.app_handle(),
        window.label(),
        &task_id,
        round,
        &base_revision,
    ))
}

#[tauri::command]
#[specta::specta]
pub fn writing_review_cancel(
    window: AppWebview,
    service: State<'_, Arc<ReviewService>>,
    task_id: String,
) -> ApiResult<()> {
    reply(service.cancel(window.label(), &task_id))
}
