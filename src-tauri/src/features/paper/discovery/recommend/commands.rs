//! Tauri commands for arXiv daily recommendation.

use super::{
    last_result, probe_embedding_endpoint, recommend, ProbeEmbeddingResult, RecommendResult,
    RecommendationEmbedding, ERR_NO_EMBEDDING,
};
use crate::app::command_util::try_vault;
use crate::core::blocking::run_blocking;
use crate::core::error::{map_err, ApiResult, AppError};
use crate::features::system::settings::AppSettingsStore;
use serde::Deserialize;
use tauri::{AppHandle, Manager};

#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RecommendArxivArgs {
    pub vault_path: String,
    /// Categories to fetch; falls back to the last run, then the defaults.
    #[serde(default)]
    pub categories: Option<Vec<String>>,
    #[serde(default)]
    pub top_n: Option<usize>,
    /// Recompute even when today's stored run covers the same categories.
    #[serde(default)]
    pub force: bool,
}

/// Rank today's arXiv papers against the Vault library.
///
/// Reuses the stored same-day run unless `force` is set, so the vault-open
/// prewarm and repeated page opens stay free.
#[tauri::command]
#[specta::specta]
pub async fn recommend_arxiv(
    app: AppHandle,
    args: RecommendArxivArgs,
) -> ApiResult<RecommendResult> {
    let vault = try_vault!(&args.vault_path);
    // Read managed state before awaiting: the guard must not cross an await.
    let external = || {
        app.state::<AppSettingsStore>()
            .embedding_config()
            .map(|(base_url, api_key, model)| RecommendationEmbedding {
                identity: model.clone(),
                config: agentero_core::features::paper::discovery::embeddings::EmbeddingConfig {
                    base_url,
                    api_key,
                    model,
                },
                expected_dim: None,
            })
    };
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    let embedding = match app
        .state::<super::managed_embedding::ManagedEmbedding>()
        .endpoint()
    {
        Ok(local) => local.or_else(external),
        Err(error) => return map_err(error),
    };
    #[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
    let embedding = external();
    match recommend(&vault, args.categories, args.top_n, args.force, embedding).await {
        Ok(result) => ApiResult::ok(result),
        Err(e) => map_err(e),
    }
}

#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RecommendArxivLastArgs {
    pub vault_path: String,
}

/// Stored recommendation run, if any — lets the page render before refreshing.
#[tauri::command]
#[specta::specta]
pub async fn recommend_arxiv_last(
    args: RecommendArxivLastArgs,
) -> ApiResult<Option<RecommendResult>> {
    run_blocking(move || {
        let vault = try_vault!(&args.vault_path);
        match last_result(&vault) {
            Ok(result) => ApiResult::ok(result),
            Err(e) => map_err(e),
        }
    })
    .await
}

#[derive(Debug, Default, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ProbeEmbeddingArgs {
    /// Override the stored base URL. Empty / missing keeps the stored value.
    #[serde(default)]
    pub base_url: Option<String>,
    /// Override the stored API key. Empty / missing keeps the stored value.
    /// The Host's `*` mask is also treated as "use the stored secret".
    #[serde(default)]
    pub api_key: Option<String>,
    /// Override the stored model. Empty / missing keeps the stored value.
    #[serde(default)]
    pub model: Option<String>,
}

/// Liveness check for the user's configured embedding endpoint.
///
/// Reads the stored embedding config; the optional args let the caller
/// (typically the Agent settings pane) probe a draft that has not been
/// committed yet. Returns `ERR_NO_EMBEDDING` when nothing is configured so
/// the UI can route the user to the settings page.
#[tauri::command]
#[specta::specta]
pub async fn probe_embedding(
    app: AppHandle,
    args: ProbeEmbeddingArgs,
) -> ApiResult<ProbeEmbeddingResult> {
    // Read managed state before awaiting: the guard must not cross an await.
    let settings = app.state::<AppSettingsStore>();
    let uses_builtin = settings.embedding_is_builtin();
    let stored = settings.embedding_config();
    let (base_url, api_key, model) = match stored {
        Some(triple) => triple,
        None => return ApiResult::err(AppError::message(ERR_NO_EMBEDDING)),
    };
    // The built-in key is shared, not the caller's, so an override would let
    // any webview redirect it to an arbitrary host.
    let (resolved_base, resolved_key, resolved_model) = if uses_builtin {
        (base_url, api_key, model)
    } else {
        let override_base = args
            .base_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let override_key = args
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.chars().all(|c| c == '*'));
        let override_model = args
            .model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        (
            override_base.unwrap_or(&base_url).to_string(),
            override_key.map(|s| s.to_string()).or(api_key),
            override_model.unwrap_or(&model).to_string(),
        )
    };
    if resolved_base.trim().is_empty() || resolved_model.trim().is_empty() {
        return ApiResult::err(AppError::message(ERR_NO_EMBEDDING));
    }
    match probe_embedding_endpoint(&resolved_base, resolved_key.as_deref(), &resolved_model).await {
        Ok(result) => ApiResult::ok(result),
        Err(e) => map_err(e),
    }
}

#[tauri::command]
#[specta::specta]
pub async fn configure_local_embedding(
    app: AppHandle,
    action: String,
    model_path: Option<String>,
    projector_path: Option<String>,
    prefer_gpu: bool,
) -> ApiResult<Option<u32>> {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        match super::managed_embedding::configure(
            &app,
            &action,
            model_path,
            projector_path,
            prefer_gpu,
        )
        .await
        {
            Ok(dim) => ApiResult::ok(dim.map(|value| value as u32)),
            Err(error) => map_err(error),
        }
    }
    #[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
    {
        let _ = (app, action, model_path, projector_path, prefer_gpu);
        ApiResult::err(AppError::message("recommend.local_embedding_unsupported"))
    }
}

#[tauri::command]
#[specta::specta]
pub async fn paper_semantic(
    app: AppHandle,
    vault_path: String,
    action: String,
    input: String,
    offset: u32,
    limit: u32,
) -> ApiResult<agentero_core::json::JsonValue> {
    let vault = try_vault!(&vault_path);
    match semantic_dispatch(
        &app,
        &vault,
        &action,
        &input,
        offset as usize,
        limit as usize,
        false,
    )
    .await
    {
        Ok(value) => ApiResult::ok(agentero_core::json::JsonValue(value)),
        Err(error) => map_err(error),
    }
}

pub(crate) async fn semantic_dispatch(
    app: &AppHandle,
    vault: &std::path::Path,
    action: &str,
    input: &str,
    offset: usize,
    limit: usize,
    force: bool,
) -> Result<serde_json::Value, AppError> {
    use agentero_core::features::paper::discovery::semantic_index;
    if action == "status" {
        return Ok(serde_json::to_value(semantic_index::status(vault, None)?)?);
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        let service = app.state::<super::managed_embedding::ManagedEmbedding>();
        if action == "cancel" {
            service.cancel_index(vault);
            return Ok(serde_json::Value::Null);
        }
        let endpoint = service.endpoint()?.ok_or_else(|| {
            AppError::domain(
                "paper_semantic_model_missing",
                "local embedding model is not selected",
            )
        })?;
        let model = semantic_index::SemanticModel {
            config: endpoint.config,
            identity: endpoint.identity,
            dim: endpoint
                .expected_dim
                .ok_or_else(|| AppError::message("missing local embedding dimension"))?,
        };
        match action {
            "rebuild" => Ok(serde_json::to_value(
                service
                    .rebuild_index(vault, &model, input, offset, limit, force)
                    .await?,
            )?),
            "query" => Ok(serde_json::to_value(
                semantic_index::query(vault, &model, input, limit).await?,
            )?),
            _ => Err(AppError::message("unknown paper semantic action")),
        }
    }
    #[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
    {
        let _ = (app, input, offset, limit, force);
        Err(AppError::domain(
            "paper_semantic_unsupported",
            "local embedding requires Windows x64",
        ))
    }
}
