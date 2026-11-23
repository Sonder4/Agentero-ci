//! Explicit import from the user's persisted gh login, never inherited CI tokens.

use super::authorization;
use crate::error::AppError;
use std::time::Duration;

pub async fn read_token() -> Result<String, AppError> {
    let gh = crate::process::resolve_command("gh")
        .ok_or_else(|| AppError::domain("forge_cli_missing", "GitHub CLI was not found"))?;
    let mut command = tokio::process::Command::new(gh);
    command
        .args(["auth", "token", "--hostname", "github.com"])
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1");
    for key in [
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GH_ENTERPRISE_TOKEN",
        "GITHUB_ENTERPRISE_TOKEN",
    ] {
        command.env_remove(key);
    }
    crate::process::hide_console_window_tokio(&mut command);
    let output = tokio::time::timeout(
        Duration::from_secs(10),
        crate::process::command_output(&mut command),
    )
    .await
    .map_err(|_| AppError::domain("forge_cli_timeout", "GitHub CLI did not respond"))?
    .map_err(|_| AppError::domain("forge_cli_failed", "GitHub CLI could not be started"))?;
    // Never forward stderr: it may include credentials or local paths.
    if !output.status.success() || output.stdout.len() > 4096 {
        return Err(AppError::domain(
            "forge_cli_auth",
            "GitHub CLI has no usable login",
        ));
    }
    let token = String::from_utf8(output.stdout)
        .map_err(|_| AppError::domain("forge_cli_auth", "GitHub CLI has no usable login"))?;
    authorization(&token)?;
    Ok(token.trim().to_string())
}
