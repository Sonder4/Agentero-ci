//! Windows application ownership of the local embedding server.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use agentero_core::features::paper::discovery::local_embedding::{
    import_model, model_identity, runtime,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use tokio::sync::{mpsc, Mutex as AsyncMutex};

use super::RecommendationEmbedding;
use crate::core::error::AppError;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Selection {
    model_path: PathBuf,
    projector_path: Option<PathBuf>,
    model_hash: Option<String>,
    projector_hash: Option<String>,
    prefer_gpu: bool,
}

#[derive(Default)]
pub struct ManagedEmbedding {
    state: Mutex<State>,
    serial: AsyncMutex<()>,
    index: Mutex<Option<(PathBuf, tokio_util::sync::CancellationToken)>>,
}

#[derive(Default)]
struct State {
    selected: bool,
    active: Option<(runtime::Runtime, String)>,
    pending: Option<(Arc<AtomicBool>, mpsc::Sender<()>)>,
}

struct IndexGuard<'a>(&'a ManagedEmbedding);

impl Drop for IndexGuard<'_> {
    fn drop(&mut self) {
        self.0
            .index
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .take();
    }
}

impl ManagedEmbedding {
    pub fn endpoint(&self) -> Result<Option<RecommendationEmbedding>, AppError> {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        if !state.selected {
            return Ok(None);
        }
        if let Some((runtime, identity)) = &mut state.active {
            if runtime.running() {
                return Ok(Some(RecommendationEmbedding {
                    config: runtime.config(),
                    identity: identity.clone(),
                    expected_dim: Some(runtime.dimension()),
                }));
            }
        }
        Err(AppError::message("recommend.local_embedding_not_ready"))
    }

    fn cancel(&self) {
        if let Some((cancelled, tx)) = &self
            .state
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .pending
        {
            cancelled.store(true, Ordering::Release);
            let _ = tx.try_send(());
        }
    }

    pub fn shutdown(&self) {
        self.cancel();
        self.stop_index(None);
        self.state
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .active
            .take();
    }

    fn stop_index(&self, vault: Option<&Path>) {
        if let Some((active_vault, cancel)) = self
            .index
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .as_ref()
        {
            if vault.is_none_or(|vault| vault == active_vault) {
                cancel.cancel();
            }
        }
    }

    pub fn cancel_index(&self, vault: &Path) {
        self.stop_index(Some(&agentero_core::fs::canonicalize_best_effort(vault)));
    }

    pub async fn rebuild_index(
        &self,
        vault: &Path,
        model: &agentero_core::features::paper::discovery::semantic_index::SemanticModel,
        prefix: &str,
        offset: usize,
        limit: usize,
        force: bool,
    ) -> Result<agentero_core::features::paper::discovery::semantic_index::RebuildReport, AppError>
    {
        let token = tokio_util::sync::CancellationToken::new();
        {
            let mut index = self.index.lock().unwrap_or_else(|err| err.into_inner());
            if index.is_some() {
                return Err(AppError::domain(
                    "paper_semantic_index_locked",
                    "semantic index rebuild is already running",
                ));
            }
            *index = Some((
                agentero_core::fs::canonicalize_best_effort(vault),
                token.clone(),
            ));
        }
        let _guard = IndexGuard(self);
        tokio::select! {
            biased;
            _ = token.cancelled() => Err(AppError::domain("paper_semantic_cancelled", "semantic index rebuild cancelled")),
            result = agentero_core::features::paper::discovery::semantic_index::rebuild(vault, model, prefix, offset, limit, force) => result,
        }
    }

    pub fn restore(app: &AppHandle) {
        let Ok(bytes) = std::fs::read(selection_file()) else {
            return;
        };
        let Ok(selection) = serde_json::from_slice(&bytes) else {
            return;
        };
        app.state::<Self>()
            .state
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .selected = true;
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(err) = app.state::<Self>().select(&app, selection).await {
                log::warn!(target: "agentero::embedding", "managed embedding restore failed: {err}");
            }
        });
    }

    async fn select(&self, app: &AppHandle, selection: Selection) -> Result<usize, AppError> {
        let _serial = self
            .serial
            .try_lock()
            .map_err(|_| AppError::message("recommend.local_embedding_busy"))?;
        let (tx, mut rx) = mpsc::channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        self.state
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .pending = Some((cancelled.clone(), tx));
        let result = async {
            let install = std::env::current_exe()?.parent().ok_or_else(|| AppError::message("missing installation directory"))?.to_owned();
            let runtime_dir = app.path().resource_dir().map_err(|_| AppError::message("missing resource directory"))?.join("embedding-runtime");
            #[cfg(debug_assertions)]
            let runtime_dir = if runtime_dir.is_dir() { runtime_dir } else {
                Path::new(env!("CARGO_MANIFEST_DIR")).join("embedding-runtime")
            };
            let imported = tokio::task::spawn_blocking(move || {
                let cancelled = || cancelled.load(Ordering::Acquire);
                let model = import_model(&install, &selection.model_path, selection.model_hash.as_deref(), cancelled)?;
                let projector = selection.projector_path.as_deref().map(|path| {
                    import_model(&install, path, selection.projector_hash.as_deref(), cancelled)
                }).transpose()?;
                Ok::<_, std::io::Error>((model, projector, selection.prefer_gpu))
            }).await.map_err(|_| AppError::message("managed GGUF import worker failed"))??;
            let (model, projector, prefer_gpu) = imported;
            let runtime = tokio::select! {
                biased;
                _ = rx.recv() => return Err(AppError::message("recommend.local_embedding_cancelled")),
                result = runtime::start(&runtime_dir, &model, projector.as_ref(), prefer_gpu) => result?,
            };
            let dim = runtime.dimension();
            let identity = model_identity(&model, projector.as_ref(), dim);
            let configured = Selection {
                model_path: model.path,
                projector_path: projector.as_ref().map(|entry| entry.path.clone()),
                model_hash: Some(model.sha256),
                projector_hash: projector.map(|entry| entry.sha256),
                prefer_gpu,
            };
            let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
            if state.pending.as_ref().is_some_and(|(cancelled, _)| cancelled.load(Ordering::Acquire)) {
                return Err(AppError::message("recommend.local_embedding_cancelled"));
            }
            let path = selection_file();
            if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
            agentero_core::fs::json_store(&path, &configured)?;
            self.stop_index(None);
            state.active = Some((runtime, identity));
            state.selected = true;
            Ok(dim)
        }.await;
        self.state
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .pending = None;
        result
    }

    fn use_external(&self) -> Result<(), AppError> {
        let _serial = self
            .serial
            .try_lock()
            .map_err(|_| AppError::message("recommend.local_embedding_busy"))?;
        match std::fs::remove_file(selection_file()) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        self.stop_index(None);
        state.selected = false;
        state.active = None;
        Ok(())
    }
}

fn selection_file() -> PathBuf {
    agentero_core::paths::agentero_config_dir().join("local-embedding.json")
}

fn explicit_path(value: String) -> Result<PathBuf, AppError> {
    let path = Path::new(value.trim());
    if !path.is_absolute() {
        return Err(AppError::message("select an absolute GGUF path"));
    }
    Ok(path.to_owned())
}

pub async fn configure(
    app: &AppHandle,
    action: &str,
    model_path: Option<String>,
    projector_path: Option<String>,
    prefer_gpu: bool,
) -> Result<Option<usize>, AppError> {
    let service = app.state::<ManagedEmbedding>();
    match action {
        "load" => {
            let model_path = explicit_path(model_path.unwrap_or_default())?;
            let projector_path = projector_path
                .filter(|value| !value.trim().is_empty())
                .map(explicit_path)
                .transpose()?;
            service
                .select(
                    app,
                    Selection {
                        model_path,
                        projector_path,
                        model_hash: None,
                        projector_hash: None,
                        prefer_gpu,
                    },
                )
                .await
                .map(Some)
        }
        "status" => service
            .endpoint()
            .map(|item| item.and_then(|endpoint| endpoint.expected_dim)),
        "cancel" => {
            service.cancel();
            Ok(None)
        }
        "external" => service.use_external().map(|()| None),
        _ => Err(AppError::message("invalid managed embedding action")),
    }
}
