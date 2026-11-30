use std::io::{self, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::process::{Child, Command};

use super::{
    model_identity, ImportedModel, GEMMA2_Q8_PROJECTOR_SHA256, GEMMA2_Q8_SHA256, RUNTIME_RELEASE,
};
use crate::error::AppError;
use crate::features::paper::discovery::embeddings::{self, EmbeddingConfig};

pub struct Runtime {
    config: EmbeddingConfig,
    dim: usize,
    child: Child,
}

impl Runtime {
    pub fn config(&self) -> EmbeddingConfig {
        self.config.clone()
    }

    pub fn dimension(&self) -> usize {
        self.dim
    }

    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

/// Try GPU offload on the pinned Vulkan build before the CPU fallback.
/// Dropping the returned runtime or cancelling this future terminates its child.
pub async fn start(
    runtime_dir: &Path,
    model: &ImportedModel,
    projector: Option<&ImportedModel>,
    prefer_gpu: bool,
) -> Result<Runtime, AppError> {
    if model.sha256 == GEMMA2_Q8_SHA256
        && projector.is_none_or(|file| file.sha256 != GEMMA2_Q8_PROJECTOR_SHA256)
    {
        return Err(AppError::message(
            "EmbeddingGemma 2 Q8_0 requires its matching projector",
        ));
    }
    if prefer_gpu {
        match launch(runtime_dir, model, projector, "vulkan").await {
            Ok(runtime) => return Ok(runtime),
            Err(_) => {
                log::info!(target: "agentero::embedding", "managed Vulkan embedding unavailable; trying CPU")
            }
        }
    }
    launch(runtime_dir, model, projector, "cpu").await
}

async fn launch(
    runtime_dir: &Path,
    model: &ImportedModel,
    projector: Option<&ImportedModel>,
    backend: &str,
) -> Result<Runtime, AppError> {
    let dir = runtime_dir.join(RUNTIME_RELEASE).join(backend);
    let exe = dir
        .join("llama-server.exe")
        .canonicalize()
        .map_err(|error| {
            AppError::message(format!(
                "managed embedding runtime is unavailable ({backend}): {}",
                error.kind()
            ))
        })?;
    let port = {
        let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        socket.local_addr()?.port()
    };
    let key = uuid::Uuid::new_v4().simple().to_string();
    let mut key_file = tempfile::NamedTempFile::new()?;
    writeln!(key_file, "{key}")?;
    key_file.as_file().sync_all()?;
    let port = port.to_string();
    // The probe uses the same HTTP client protocol as ranking. Its alias is only
    // a wire label during the probe; the cache identity includes measured dim.
    let initial_alias = model_identity(model, projector, 0);
    let offload = if backend == "cpu" { "0" } else { "99" };
    let mut command = Command::new(exe);
    command
        .current_dir(dir)
        .args([
            "--host",
            "127.0.0.1",
            "--port",
            &port,
            "--embedding",
            "--no-webui",
        ])
        .args([
            "--parallel",
            "1",
            "--threads",
            "4",
            "--threads-batch",
            "4",
            "--n-gpu-layers",
            offload,
            "--alias",
            &initial_alias,
        ])
        .arg("--model")
        .arg(&model.path)
        .arg("--api-key-file")
        .arg(key_file.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for (name, _) in std::env::vars_os() {
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("LLAMA_")
        {
            command.env_remove(name);
        }
    }
    if model.sha256 == GEMMA2_Q8_SHA256 {
        command.args([
            "--pooling",
            "mean",
            "--embd-normalize",
            "2",
            "-c",
            "8192",
            "-b",
            "8192",
            "-ub",
            "8192",
        ]);
    }
    if let Some(projector) = projector {
        command.arg("--mmproj").arg(&projector.path);
        if backend == "cpu" {
            command.arg("--no-mmproj-offload");
        }
    }
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

    let mut child = command.spawn().map_err(|error| {
        AppError::message(format!(
            "managed embedding process failed to start ({backend}): {}",
            error.kind()
        ))
    })?;
    let base_url = format!("http://127.0.0.1:{port}/v1");
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| AppError::message("cannot initialize local embeddings HTTP client"))?;
    let probe = async {
        let health = format!("http://127.0.0.1:{port}/health");
        loop {
            if child.try_wait()?.is_some() {
                return Err(AppError::message(format!(
                    "managed embedding process exited during loading ({backend})"
                )));
            }
            if client
                .get(&health)
                .send()
                .await
                .is_ok_and(|response| response.status().is_success())
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let texts = [
            "Local embedding readiness check".into(),
            "本地嵌入模型就绪检测".into(),
        ];
        let endpoint = embeddings::resolve_endpoint(&base_url);
        let vectors =
            embeddings::embed_batch(&client, &endpoint, Some(&key), &initial_alias, &texts)
                .await
                .map_err(|_| {
                    AppError::message("the GGUF model did not return a valid embedding response")
                })?;
        validate_vectors(&vectors).map_err(AppError::from)
    };
    let dim = tokio::time::timeout(Duration::from_secs(90), probe)
        .await
        .map_err(|_| {
            AppError::message(format!("managed embedding startup timed out ({backend})"))
        })??;
    if model.sha256 == GEMMA2_Q8_SHA256 && dim != 768 {
        return Err(AppError::message(
            "EmbeddingGemma 2 Q8_0 returned an unexpected dimension",
        ));
    }
    log::info!(target: "agentero::embedding", "managed embedding ready runtime={RUNTIME_RELEASE} backend={backend} dimension={dim}");
    Ok(Runtime {
        child,
        dim,
        config: EmbeddingConfig {
            base_url,
            api_key: Some(key),
            model: initial_alias,
        },
    })
}

fn validate_vectors(vectors: &[Vec<f32>]) -> io::Result<usize> {
    let dim = vectors.first().map_or(0, Vec::len);
    if dim == 0
        || dim > 16_384
        || vectors.iter().any(|vec| {
            vec.len() != dim || vec.iter().any(|n| !n.is_finite()) || !vec.iter().any(|n| *n != 0.0)
        })
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "embedding dimensions are inconsistent",
        ));
    }
    Ok(dim)
}
