//! Recycle-bin commands: undoable delete + restore (local + remote).

use crate::core::blocking::run_blocking;
use crate::core::error::{map_err, ApiResult};
use crate::core::log_util::{trunc, OpTimer};
use crate::core::remote::parse_remote_handle;
use crate::features::jobs::{emit_job_changed, JobCenter};
use crate::features::vault::trash;
use crate::features::vault::trash::remote_ops::RemoteTrashOps;
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::State;

#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PathTrashArgs {
    pub vault_path: String,
    /// Vault-relative paths to move into the recycle bin.
    pub rels: Vec<String>,
}

/// Move files/folders into the vault recycle bin (undoable delete).
#[tauri::command]
#[specta::specta]
pub async fn path_trash(
    app: tauri::AppHandle,
    remote: State<'_, Arc<dyn RemoteTrashOps>>,
    center: State<'_, JobCenter>,
    args: PathTrashArgs,
) -> Result<ApiResult<trash::TrashResult>, String> {
    let n = args.rels.len();
    let op = OpTimer::start_with("path_trash", format!("count={n}"));
    if let Some(sid) = parse_remote_handle(args.vault_path.trim()) {
        match remote.trash_paths_remote(sid, &args.rels).await {
            Ok(res) => {
                op.finish_ok_extra(format!(
                    "batch_id={} count={}",
                    trunc(&res.batch_id, 40),
                    res.count
                ));
                Ok(ApiResult::ok(res))
            }
            Err(e) => {
                op.finish_err(&e);
                Ok(map_err(e))
            }
        }
    } else {
        let vault = PathBuf::from(args.vault_path.trim());
        let work_vault = vault.clone();
        let mut result = run_blocking(move || match trash::trash_paths(&work_vault, &args.rels) {
            Ok(res) => ApiResult::ok(res),
            Err(e) if e.code() == "trash_catalog" => {
                let removed: Vec<String> = args
                    .rels
                    .iter()
                    .map(|raw| crate::core::fs::normalize_rel_separators(raw))
                    .filter(|rel| !work_vault.join(rel).exists())
                    .collect();
                ApiResult::err_with_details(e, serde_json::json!({"removed": removed}))
            }
            Err(e) => map_err(e),
        })
        .await;
        let removed = result
            .data
            .as_ref()
            .map(|res| res.rels.clone())
            .or_else(|| {
                result
                    .error
                    .as_ref()
                    .and_then(|error| error.details.as_ref())
                    .and_then(|details| serde_json::from_value(details["removed"].clone()).ok())
            })
            .unwrap_or_default();
        let mut cancelled = 0usize;
        for rel in removed {
            for snapshot in center.cancel_for_paper(&vault, &rel).await {
                emit_job_changed(&app, snapshot);
                cancelled += 1;
            }
        }
        if cancelled > 0 {
            center.drain_and_spawn(&app).await;
        }
        match (&result.data, &result.error) {
            (Some(res), _) => op.finish_ok_extra(format!(
                "batch_id={} count={} jobs_cancelled={cancelled}",
                trunc(&res.batch_id, 40),
                res.count,
            )),
            (_, Some(error)) => op.finish_err_msg(&error.code, &error.message),
            _ => op.finish_ok(),
        }
        if let Some(error) = &mut result.error {
            error.details = None;
        }
        Ok(result)
    }
}

#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TrashVaultArgs {
    pub vault_path: String,
}

/// List every item currently in the recycle bin (Recycle Bin view).
#[tauri::command]
#[specta::specta]
pub async fn path_list_trash(
    remote: State<'_, Arc<dyn RemoteTrashOps>>,
    args: TrashVaultArgs,
) -> Result<ApiResult<Vec<trash::TrashEntry>>, String> {
    if let Some(sid) = parse_remote_handle(args.vault_path.trim()) {
        match remote.list_trash_remote(sid).await {
            Ok(items) => Ok(ApiResult::ok(items)),
            Err(e) => Ok(map_err(e)),
        }
    } else {
        let vault = PathBuf::from(args.vault_path.trim());
        Ok(run_blocking(move || match trash::list_trash(&vault) {
            Ok(items) => ApiResult::ok(items),
            Err(e) => map_err(e),
        })
        .await)
    }
}

/// Empty the entire recycle bin (permanent).
#[tauri::command]
#[specta::specta]
pub async fn path_purge_trash(
    remote: State<'_, Arc<dyn RemoteTrashOps>>,
    args: TrashVaultArgs,
) -> Result<ApiResult<()>, String> {
    let op = OpTimer::start("path_purge_trash");
    if let Some(sid) = parse_remote_handle(args.vault_path.trim()) {
        match remote.purge_all_remote(sid).await {
            Ok(()) => {
                op.finish_ok();
                Ok(ApiResult::ok(()))
            }
            Err(e) => {
                op.finish_err(&e);
                Ok(map_err(e))
            }
        }
    } else {
        let vault = PathBuf::from(args.vault_path.trim());
        Ok(run_blocking(move || match trash::purge_all(&vault) {
            Ok(()) => {
                op.finish_ok();
                ApiResult::ok(())
            }
            Err(e) => {
                op.finish_err(&e);
                map_err(e)
            }
        })
        .await)
    }
}

#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TrashItemArgs {
    pub vault_path: String,
    pub batch_id: String,
    /// Basename of the stored copy inside the batch (from `path_list_trash`).
    pub stored: String,
}

#[derive(Debug, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PathRestoreItemResult {
    /// Vault-relative path the item was restored to.
    pub rel: String,
}

/// Restore a single recycle-bin item to its original path.
#[tauri::command]
#[specta::specta]
pub async fn path_restore_item(
    remote: State<'_, Arc<dyn RemoteTrashOps>>,
    args: TrashItemArgs,
) -> Result<ApiResult<PathRestoreItemResult>, String> {
    let op = OpTimer::start_with(
        "path_restore_item",
        format!(
            "batch_id={} stored={}",
            trunc(&args.batch_id, 40),
            trunc(&args.stored, 80)
        ),
    );
    if let Some(sid) = parse_remote_handle(args.vault_path.trim()) {
        match remote
            .restore_item_remote(sid, &args.batch_id, &args.stored)
            .await
        {
            Ok(rel) => {
                op.finish_ok_extra(format!("rel={}", trunc(&rel, 120)));
                Ok(ApiResult::ok(PathRestoreItemResult { rel }))
            }
            Err(e) => {
                op.finish_err(&e);
                Ok(map_err(e))
            }
        }
    } else {
        let vault = PathBuf::from(args.vault_path.trim());
        Ok(run_blocking(
            move || match trash::restore_item(&vault, &args.batch_id, &args.stored) {
                Ok(rel) => {
                    op.finish_ok_extra(format!("rel={}", trunc(&rel, 120)));
                    ApiResult::ok(PathRestoreItemResult { rel })
                }
                Err(e) => {
                    op.finish_err(&e);
                    map_err(e)
                }
            },
        )
        .await)
    }
}

/// Permanently delete a single recycle-bin item.
#[tauri::command]
#[specta::specta]
pub async fn path_purge_item(
    remote: State<'_, Arc<dyn RemoteTrashOps>>,
    args: TrashItemArgs,
) -> Result<ApiResult<()>, String> {
    let op = OpTimer::start_with(
        "path_purge_item",
        format!(
            "batch_id={} stored={}",
            trunc(&args.batch_id, 40),
            trunc(&args.stored, 80)
        ),
    );
    if let Some(sid) = parse_remote_handle(args.vault_path.trim()) {
        match remote
            .purge_item_remote(sid, &args.batch_id, &args.stored)
            .await
        {
            Ok(()) => {
                op.finish_ok();
                Ok(ApiResult::ok(()))
            }
            Err(e) => {
                op.finish_err(&e);
                Ok(map_err(e))
            }
        }
    } else {
        let vault = PathBuf::from(args.vault_path.trim());
        Ok(run_blocking(
            move || match trash::purge_item(&vault, &args.batch_id, &args.stored) {
                Ok(()) => {
                    op.finish_ok();
                    ApiResult::ok(())
                }
                Err(e) => {
                    op.finish_err(&e);
                    map_err(e)
                }
            },
        )
        .await)
    }
}
