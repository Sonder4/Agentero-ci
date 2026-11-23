//! Git hosting IPC. Raw credentials are resolved and imported only in Host.

pub mod github_commands;

use crate::core::error::{ApiResult, AppError};
use crate::features::system::settings::AppSettingsStore;
use agentero_core::features::forge::{gh, github::GitHub, ForgeAccount, GitHostingProvider};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct GitHubAuthStatus {
    pub configured: bool,
    pub account: Option<ForgeAccount>,
    pub gh_cli_authenticated: bool,
    pub problem: Option<String>,
}

fn report<T: Serialize>(operation: &str, result: Result<T, AppError>) -> ApiResult<T> {
    match result {
        Ok(value) => {
            log::info!(target: "agentero::forge", "op={operation} result=ok");
            ApiResult::ok(value)
        }
        Err(error) => {
            log::warn!(target: "agentero::forge", "op={operation} code={}", error.code());
            ApiResult::err(error)
        }
    }
}

fn configured_token(store: &AppSettingsStore) -> Result<String, AppError> {
    store
        .github_token()
        .ok_or_else(|| AppError::domain("forge_not_configured", "GitHub is not connected"))
}

fn ensure_current(store: &AppSettingsStore, token: &str) -> Result<(), AppError> {
    if store.github_token().as_deref() == Some(token) {
        Ok(())
    } else {
        Err(AppError::domain(
            "forge_auth_changed",
            "GitHub connection changed",
        ))
    }
}

#[tauri::command]
#[specta::specta]
pub async fn github_auth_status(app: AppHandle) -> ApiResult<GitHubAuthStatus> {
    let store = app.state::<AppSettingsStore>();
    let token = store.github_token();
    let (account, gh_cli_authenticated) = tokio::join!(
        async {
            match token.as_deref() {
                Some(token) => async { GitHub::new(token)?.current_user().await.map(Some) }.await,
                None => Ok(None),
            }
        },
        async { gh::read_token().await.is_ok() }
    );
    if token != store.github_token() {
        return report(
            "github.auth.status",
            Err(AppError::domain(
                "forge_auth_changed",
                "GitHub connection changed",
            )),
        );
    }
    let (account, problem) = match account {
        Ok(account) => (account, None),
        Err(error) => {
            log::warn!(target: "agentero::forge", "op=github.auth.status code={}", error.code());
            (None, Some(error.code().to_string()))
        }
    };
    ApiResult::ok(GitHubAuthStatus {
        configured: token.is_some(),
        account,
        gh_cli_authenticated,
        problem,
    })
}

#[tauri::command]
#[specta::specta]
pub async fn github_auth_test(app: AppHandle) -> ApiResult<ForgeAccount> {
    let store = app.state::<AppSettingsStore>();
    report(
        "github.auth.test",
        async {
            let token = configured_token(&store)?;
            let account = GitHub::new(&token)?.current_user().await?;
            ensure_current(&store, &token)?;
            Ok(account)
        }
        .await,
    )
}

#[tauri::command]
#[specta::specta]
pub async fn github_auth_import_gh(app: AppHandle) -> ApiResult<ForgeAccount> {
    let store = app.state::<AppSettingsStore>();
    report(
        "github.auth.import_gh",
        async {
            let expected = store.github_token();
            let token = gh::read_token().await?;
            let account = GitHub::new(&token)?.current_user().await?;
            let redacted = store.import_github_token(token, expected.as_deref())?;
            let _ = app.emit("settings:changed", &redacted);
            Ok(account)
        }
        .await,
    )
}
