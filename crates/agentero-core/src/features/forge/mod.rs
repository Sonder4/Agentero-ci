//! Git hosting clients. Credentials stay with the calling Host.

pub mod gh;
pub mod github;
mod transport;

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

#[derive(Clone, Debug, Deserialize, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ForgeRepository {
    pub id: String,
    pub path: String,
    pub url: String,
    pub clone_url: String,
    pub private: bool,
    pub default_branch: Option<String>,
    pub can_push: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ForgeRepositoryPage {
    pub items: Vec<ForgeRepository>,
    pub next_page: Option<u32>,
    pub total: Option<u64>,
    pub incomplete: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ForgeIssue {
    pub number: u64,
    pub url: String,
}

#[derive(Debug)]
pub struct RepositoryQuery {
    pub search: Option<String>,
    pub page: u32,
    pub per_page: u32,
}

impl RepositoryQuery {
    fn validate(&self) -> Result<(), AppError> {
        if !(1..=1000).contains(&self.page)
            || !(1..=100).contains(&self.per_page)
            || self
                .search
                .as_ref()
                .is_some_and(|query| query.chars().count() > 256)
        {
            return Err(AppError::domain(
                "forge_invalid_request",
                "Invalid repository query",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Serialize)]
pub struct NewIssue {
    pub title: String,
    pub body: String,
    pub labels: Vec<String>,
}

impl NewIssue {
    fn validate(&self) -> Result<(), AppError> {
        if self.title.trim().is_empty()
            || self.title.chars().count() > 256
            || self.title.chars().any(char::is_control)
            || self.body.len() > 65_536
            || self.labels.len() > 100
            || self.labels.iter().any(|label| {
                label.trim().is_empty()
                    || label.chars().count() > 50
                    || label.chars().any(char::is_control)
            })
        {
            return Err(AppError::domain(
                "forge_invalid_request",
                "Invalid issue title, body or labels",
            ));
        }
        Ok(())
    }
}

/// Provider-owned API/auth differences; local Git transport remains independent.
#[async_trait::async_trait]
pub trait GitHostingProvider: Send + Sync {
    async fn current_user(&self) -> Result<ForgeAccount, AppError>;
    async fn repositories(&self, query: &RepositoryQuery) -> Result<ForgeRepositoryPage, AppError>;
    async fn create_issue(
        &self,
        repository: &str,
        issue: &NewIssue,
    ) -> Result<ForgeIssue, AppError>;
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
