//! GitHub REST API and explicit, Host-only import of an existing gh login.

use super::{authorization, network_error, ForgeAccount};
use crate::error::AppError;
use reqwest::header::{ACCEPT, AUTHORIZATION, USER_AGENT};
use serde::Deserialize;
use std::time::Duration;

const USER_URL: &str = "https://api.github.com/user";
const MAX_ACCOUNT_BYTES: usize = 64 * 1024;

/// Read only the account fields needed by the settings UI.
pub async fn current_user(token: &str) -> Result<ForgeAccount, AppError> {
    let response = crate::http::shared_client()?
        .get(USER_URL)
        .header(AUTHORIZATION, authorization(token)?)
        .header(ACCEPT, "application/vnd.github+json")
        .header(USER_AGENT, crate::http::USER_AGENT)
        .header("X-GitHub-Api-Version", "2022-11-28")
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|error| network_error(&error))?;
    read_account(response).await
}

async fn read_account(mut response: reqwest::Response) -> Result<ForgeAccount, AppError> {
    match response.status().as_u16() {
        200 => (),
        401 => return Err(AppError::domain("forge_auth", "Access token was rejected")),
        403 if response
            .headers()
            .get("x-ratelimit-remaining")
            .is_some_and(|v| v == "0") =>
        {
            return Err(AppError::domain(
                "forge_rate_limit",
                "GitHub API rate limit reached",
            ));
        }
        403 => return Err(AppError::domain("forge_forbidden", "GitHub denied access")),
        429 => {
            return Err(AppError::domain(
                "forge_rate_limit",
                "GitHub API rate limit reached",
            ))
        }
        _ => {
            return Err(AppError::domain(
                "forge_response",
                "GitHub returned an unexpected response",
            ))
        }
    }
    if response
        .content_length()
        .is_some_and(|size| size > MAX_ACCOUNT_BYTES as u64)
    {
        return Err(invalid_account());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| network_error(&error))?
    {
        if body.len() + chunk.len() > MAX_ACCOUNT_BYTES {
            return Err(invalid_account());
        }
        body.extend_from_slice(&chunk);
    }
    parse_account(&body)
}

#[derive(Deserialize)]
struct UserResponse {
    id: u64,
    login: String,
    name: Option<String>,
}

fn parse_account(body: &[u8]) -> Result<ForgeAccount, AppError> {
    let user: UserResponse = serde_json::from_slice(body).map_err(|_| invalid_account())?;
    if user.id == 0
        || user.login.is_empty()
        || user.login.len() > 100
        || !user
            .login
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return Err(invalid_account());
    }
    Ok(ForgeAccount {
        id: user.id.to_string(),
        login: user.login,
        name: user.name,
    })
}

fn invalid_account() -> AppError {
    AppError::domain("forge_response", "GitHub returned an invalid account")
}

pub fn gh_cli_installed() -> bool {
    crate::process::resolve_command("gh").is_some()
}

/// Never return this value to the renderer, events, logs, or an Agent process.
pub async fn read_gh_token() -> Result<String, AppError> {
    let gh = crate::process::resolve_command("gh")
        .ok_or_else(|| AppError::domain("forge_cli_missing", "GitHub CLI was not found"))?;
    let mut command = tokio::process::Command::new(gh);
    command
        .args(["auth", "token", "--hostname", "github.com"])
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1");
    // Import the selected local gh account, not an inherited automation token.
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
    // Stderr can contain credentials or local paths; never forward it.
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
