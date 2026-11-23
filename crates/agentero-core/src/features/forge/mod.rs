//! Git hosting clients. Credentials stay with the calling Host.

pub mod github;

use crate::error::AppError;
use reqwest::header::HeaderValue;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ForgeAccount {
    pub id: String,
    pub login: String,
    pub name: Option<String>,
}

pub(crate) fn authorization(token: &str) -> Result<HeaderValue, AppError> {
    let token = token.trim();
    if token.is_empty()
        || token.len() > 4096
        || token.bytes().all(|byte| byte == b'*')
        || !token.bytes().all(|byte| byte.is_ascii_graphic())
    {
        return Err(AppError::domain(
            "forge_invalid_token",
            "Invalid access token",
        ));
    }
    let mut header = HeaderValue::from_str(&format!("Bearer {token}"))
        .map_err(|_| AppError::domain("forge_invalid_token", "Invalid access token"))?;
    header.set_sensitive(true);
    Ok(header)
}

pub(crate) fn network_error(error: &reqwest::Error) -> AppError {
    // Do not expose request URLs, response bodies, headers or token values.
    if error.is_timeout() {
        AppError::domain("forge_timeout", "Git hosting request timed out")
    } else {
        AppError::domain("forge_network", "Git hosting service could not be reached")
    }
}
