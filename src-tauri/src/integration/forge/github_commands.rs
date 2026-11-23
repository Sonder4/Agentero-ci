use super::{configured_token, ensure_current, report};
use crate::core::error::ApiResult;
use crate::features::system::settings::AppSettingsStore;
use agentero_core::features::forge::{
    github::GitHub, ForgeIssue, ForgeRepositoryPage, GitHostingProvider, NewIssue, RepositoryQuery,
};
use tauri::{AppHandle, Manager};

#[tauri::command]
#[specta::specta]
pub async fn github_list_repositories(
    app: AppHandle,
    query: Option<String>,
    page: Option<u32>,
    per_page: Option<u32>,
) -> ApiResult<ForgeRepositoryPage> {
    let store = app.state::<AppSettingsStore>();
    report(
        "github.repositories.list",
        async {
            let token = configured_token(&store)?;
            let repositories = GitHub::new(&token)?
                .repositories(&RepositoryQuery {
                    search: query,
                    page: page.unwrap_or(1),
                    per_page: per_page.unwrap_or(50),
                })
                .await?;
            ensure_current(&store, &token)?;
            Ok(repositories)
        }
        .await,
    )
}

/// The caller previews and confirms its draft before invoking this write.
#[tauri::command]
#[specta::specta]
pub async fn github_create_issue(
    app: AppHandle,
    owner: String,
    repo: String,
    title: String,
    body: String,
    labels: Vec<String>,
) -> ApiResult<ForgeIssue> {
    let store = app.state::<AppSettingsStore>();
    report(
        "github.issue.create",
        async {
            let token = configured_token(&store)?;
            GitHub::new(&token)?
                .create_issue(
                    &format!("{owner}/{repo}"),
                    &NewIssue {
                        title,
                        body,
                        labels,
                    },
                )
                .await
            // Preserve an acknowledged URL even if credentials changed while writing.
        }
        .await,
    )
}
