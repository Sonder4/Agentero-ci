use std::path::PathBuf;

use agentero_core::features::paper::discovery::semantic_index;
use clap::{Args, Subcommand};
use serde_json::Value;

use crate::error::CliError;
use crate::output::to_value;
use crate::resolve::{resolve_vault, GlobalOpts};

#[derive(Debug, Subcommand)]
pub enum SemanticCmd {
    /// Count stored document identities and passages.
    Status,
    /// Index a bounded range of prepared Catalog documents.
    Rebuild {
        #[command(flatten)]
        local: LocalModel,
        #[arg(long, default_value = "papers")]
        prefix: String,
        #[arg(long, default_value_t = 0)]
        offset: usize,
        #[arg(long, default_value_t = 10)]
        limit: usize,
        #[arg(long)]
        force: bool,
    },
    /// Search passages using the same local model and output dimension.
    Query {
        #[command(flatten)]
        local: LocalModel,
        query: String,
        #[arg(long, default_value_t = 10)]
        top_k: usize,
    },
}

#[derive(Debug, Args)]
pub struct LocalModel {
    #[arg(long)]
    runtime_dir: PathBuf,
    #[arg(long)]
    model: PathBuf,
    #[arg(long)]
    projector: Option<PathBuf>,
    #[arg(long)]
    gpu: bool,
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
async fn start(
    local: LocalModel,
) -> Result<
    (
        agentero_core::features::paper::discovery::local_embedding::runtime::Runtime,
        semantic_index::SemanticModel,
    ),
    CliError,
> {
    use agentero_core::features::paper::discovery::local_embedding::{
        inspect_model, model_identity, runtime,
    };
    let model = inspect_model(&local.model).map_err(agentero_core::error::AppError::from)?;
    let projector = local
        .projector
        .as_deref()
        .map(inspect_model)
        .transpose()
        .map_err(agentero_core::error::AppError::from)?;
    let runtime = runtime::start(&local.runtime_dir, &model, projector.as_ref(), local.gpu).await?;
    let dim = runtime.dimension();
    let selected = semantic_index::SemanticModel {
        config: runtime.config(),
        identity: model_identity(&model, projector.as_ref(), dim),
        dim,
    };
    Ok((runtime, selected))
}

pub async fn run(cmd: SemanticCmd, globals: &GlobalOpts) -> Result<Value, CliError> {
    let vault = resolve_vault(globals)?;
    if matches!(&cmd, SemanticCmd::Status) {
        return to_value(&semantic_index::status(&vault, None)?);
    }
    #[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
    return Err(agentero_core::error::AppError::domain(
        "paper_semantic_unsupported",
        "managed local embedding requires Windows x64",
    )
    .into());
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    tokio::select! {
        result = run_local(cmd, &vault) => result,
        _ = tokio::signal::ctrl_c() => Err(agentero_core::error::AppError::domain("paper_semantic_cancelled", "paper semantic operation cancelled").into()),
    }
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
async fn run_local(cmd: SemanticCmd, vault: &std::path::Path) -> Result<Value, CliError> {
    match cmd {
        SemanticCmd::Status => unreachable!(),
        SemanticCmd::Rebuild {
            local,
            prefix,
            offset,
            limit,
            force,
        } => {
            let (_runtime, model) = start(local).await?;
            to_value(&semantic_index::rebuild(vault, &model, &prefix, offset, limit, force).await?)
        }
        SemanticCmd::Query {
            local,
            query,
            top_k,
        } => {
            let (_runtime, model) = start(local).await?;
            to_value(&semantic_index::query(vault, &model, &query, top_k).await?)
        }
    }
}
