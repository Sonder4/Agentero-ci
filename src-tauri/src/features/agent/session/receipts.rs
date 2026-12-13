//! Keep host-generated file receipts alongside provider-owned history.
//!
//! Provider replay (`session/load`) does not carry Agentero's per-turn
//! artifacts, so the Host stores a small receipt per turn and re-attaches it
//! when the same answer text comes back. Matching is intentionally
//! conservative: a receipt is applied only when the answer hash is unique in
//! the restored transcript, so ambiguous sessions never show wrong cards.
use super::super::models::AcpHistoryLine;
use agentero_core::error::AppError;
use agentero_core::features::context::PresentedFile;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize)]
struct Receipt {
    answer_hash: String,
    sources: Vec<String>,
    files: Vec<(String, Option<String>)>,
}

fn hash(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

fn directory(vault: &Path, agent: &str, session: &str) -> Result<PathBuf, AppError> {
    let vault = vault.canonicalize()?;
    let key = serde_json::to_string(&(vault.to_string_lossy(), agent, session))?;
    Ok(agentero_core::paths::agentero_config_dir()
        .join("agent-receipts")
        .join(hash(&key)))
}

/// Persist one turn's artifacts (and cited sources) for later replay.
pub(crate) fn write(
    vault: &Path,
    agent: &str,
    provider_session: &str,
    message_id: &str,
    answer: &str,
    sources: &[String],
    artifacts: &[PresentedFile],
) -> Result<(), AppError> {
    if artifacts.is_empty() && sources.is_empty() {
        return Ok(());
    }
    if message_id.trim().is_empty() {
        return Ok(());
    }
    let dir = directory(vault, agent, provider_session)?;
    std::fs::create_dir_all(&dir)?;
    let receipt = Receipt {
        answer_hash: hash(answer.trim()),
        sources: sources.to_vec(),
        files: artifacts
            .iter()
            .map(|f| (f.path.clone(), f.title.clone()))
            .collect(),
    };
    agentero_core::fs::json_store_with(
        &dir.join(format!("{}.json", message_id.trim())),
        &receipt,
        &agentero_core::fs::AtomicOpts::OWNER_ONLY,
    )
}

/// Attach stored artifacts/sources to restored history lines.
pub(crate) fn restore(
    vault: &Path,
    agent: &str,
    provider_session: &str,
    lines: &mut [AcpHistoryLine],
) -> Result<(), AppError> {
    let dir = directory(vault, agent, provider_session)?;
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let mut by_answer: HashMap<String, Option<Receipt>> = HashMap::new();
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_file() || entry.path().extension().is_none_or(|e| e != "json") {
            continue;
        }
        let receipt: Receipt = match serde_json::from_reader(std::fs::File::open(entry.path())?) {
            Ok(receipt) => receipt,
            Err(error) => {
                log::warn!(target: "agentero::agent", "skip unreadable turn receipt: {error}");
                continue;
            }
        };
        // Ambiguous answer hashes (same text twice) stay unresolved.
        by_answer
            .entry(receipt.answer_hash.clone())
            .and_modify(|slot| *slot = None)
            .or_insert(Some(receipt));
    }
    if by_answer.is_empty() {
        return Ok(());
    }
    let mut counts = HashMap::<String, usize>::new();
    for line in lines
        .iter()
        .filter(|l| l.kind == "agent" && !l.text.trim().is_empty())
    {
        *counts.entry(hash(line.text.trim())).or_default() += 1;
    }
    let owner = vault.to_string_lossy().into_owned();
    for line in lines.iter_mut().filter(|l| l.kind == "agent") {
        let key = hash(line.text.trim());
        if counts.get(&key) != Some(&1) {
            continue;
        }
        let Some(Some(receipt)) = by_answer.remove(&key) else {
            continue;
        };
        for source in receipt.sources {
            if !line.sources.contains(&source) {
                line.sources.push(source);
            }
        }
        line.artifacts = receipt
            .files
            .into_iter()
            .map(|(path, title)| PresentedFile {
                vault: owner.clone(),
                path,
                title,
            })
            .collect();
    }
    Ok(())
}

pub(crate) fn forget(vault: &Path, agent: &str, provider_session: &str) -> Result<(), AppError> {
    match std::fs::remove_dir_all(directory(vault, agent, provider_session)?) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => Ok(result?),
    }
}
