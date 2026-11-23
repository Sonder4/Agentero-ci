use super::McpController;
use crate::core::blocking::run_blocking;
use crate::core::error::{ApiResult, AppError};
use crate::core::log_util::OpTimer;
use crate::features::agent::{managed_pi, AgentQueryPool, AgentWarmPool};
use crate::features::vault::managed_skills::open_project_paths;
use agentero_core::features::managed_mcp::{self, ManagedMcpServer};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::Manager;

#[tauri::command]
#[specta::specta]
pub async fn managed_mcp_list() -> ApiResult<Vec<ManagedMcpServer>> {
    run_blocking(|| OpTimer::start("managed_mcp_list").finish_result(managed_mcp::list())).await
}

#[derive(serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum McpLibraryAction {
    Save { server: ManagedMcpServer },
    Remove { name: String },
}

#[tauri::command]
#[specta::specta]
pub async fn managed_mcp_change(app: tauri::AppHandle, action: McpLibraryAction) -> ApiResult<()> {
    run_blocking(move || {
        let op = OpTimer::start("managed_mcp_change");
        let change = match action {
            McpLibraryAction::Save { server } => managed_mcp::save(server),
            McpLibraryAction::Remove { name } => managed_mcp::remove(&name),
        };
        op.finish_result(change.and_then(|()| sync_open(&app)))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn managed_mcp_sync(app: tauri::AppHandle, path: String) -> ApiResult<()> {
    run_blocking(move || {
        let op = OpTimer::start("managed_mcp_sync");
        let path = PathBuf::from(path.trim());
        if !path.is_absolute() || !path.is_dir() {
            return op.finish_result(Err(AppError::message(
                "Enter an absolute local project folder",
            )));
        }
        op.finish_result(sync_project(&app, &path))
    })
    .await
}

pub(crate) fn sync_project(app: &tauri::AppHandle, path: &Path) -> Result<(), AppError> {
    let status = app.state::<Arc<McpController>>().status();
    managed_mcp::sync_project(path, status.url.as_deref())
}

pub(crate) fn sync_open(app: &tauri::AppHandle) -> Result<(), AppError> {
    use crate::features::agent::models::AgentTemplate;
    let status = app.state::<Arc<McpController>>().status();
    let mut errors = Vec::new();
    for path in open_project_paths(app) {
        if let Err(error) = managed_mcp::sync_project(&path, status.url.as_deref()) {
            errors.push(format!("{}: {error}", path.display()));
        }
    }
    let home = managed_pi::home();
    if home.is_dir() {
        if let Err(error) = managed_mcp::sync_pi(&home, status.url.as_deref()) {
            errors.push(format!("Managed Pi: {error}"));
        }
    }
    // Keep the project and per-session ACP MCP transport separate. Only idle
    // connections are dropped, so new sessions pick up the project config.
    if let Ok(state) = app
        .state::<crate::features::agent::AgentRegistry>()
        .snapshot()
    {
        for entry in state.agents.into_iter().filter(|entry| {
            matches!(
                entry.template,
                AgentTemplate::ClaudeAcp
                    | AgentTemplate::CodexAcp
                    | AgentTemplate::Dsh
                    | AgentTemplate::Pi
                    | AgentTemplate::BuiltinPi
            )
        }) {
            app.state::<Arc<AgentWarmPool>>().discard_agent(&entry.id);
            app.state::<Arc<AgentQueryPool>>().discard_agent(&entry.id);
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(AppError::message(errors.join("\n")))
    }
}
