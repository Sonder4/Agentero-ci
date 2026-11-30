//! Semantic retrieval over Catalog papers and their prepared PAPER.md.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::time::Duration;

use rusqlite::params;
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::embeddings::{self, EmbeddingConfig};
use super::local_embedding::GEMMA2_Q8_SHA256;
use crate::error::AppError;
use crate::features::paper::catalog::{catalog_db_path, papers, with_catalog};

const NOMIC_15_Q4_SHA256: &str = "d4e388894e09cf3816e8b0896d81d265b55e7a9fff9ab03fe8bf4ef5e11295ac";
const MAX_BODY_BYTES: u64 = 2 * 1024 * 1024;
const CHUNK_CHARS: usize = 850;
const CREATE: &str = "CREATE TABLE IF NOT EXISTS paper_semantic_passage (
    profile TEXT NOT NULL, paper_id TEXT NOT NULL, paper_path TEXT NOT NULL,
    body_hash TEXT NOT NULL, ordinal INTEGER NOT NULL, line INTEGER NOT NULL, vector BLOB NOT NULL,
    PRIMARY KEY (profile, paper_id, ordinal))";

enum RetrievalRecipe {
    Plain,
    Gemma2,
    Nomic15,
}

pub struct SemanticModel {
    pub config: EmbeddingConfig,
    pub identity: String,
    pub dim: usize,
}

impl SemanticModel {
    pub fn profile(&self) -> String {
        let recipe = match self.recipe() {
            RetrievalRecipe::Plain => "plain",
            RetrievalRecipe::Gemma2 => "gemma2",
            RetrievalRecipe::Nomic15 => "nomic15",
        };
        format!("paper-body-v1/{recipe}/{}/{}", self.dim, self.identity)
    }

    fn recipe(&self) -> RetrievalRecipe {
        let prefix = format!(
            "local-llama.cpp-{}-",
            super::local_embedding::RUNTIME_RELEASE
        );
        let hash = self
            .identity
            .strip_prefix(&prefix)
            .and_then(|identity| identity.split_once('-'))
            .map(|(hash, _)| hash);
        match hash {
            Some(GEMMA2_Q8_SHA256) => RetrievalRecipe::Gemma2,
            Some(NOMIC_15_Q4_SHA256) => RetrievalRecipe::Nomic15,
            _ => RetrievalRecipe::Plain,
        }
    }

    fn document(&self, title: &str, text: &str) -> String {
        match self.recipe() {
            RetrievalRecipe::Gemma2 => format!(
                "title: {} | text: {text}",
                if title.is_empty() { "none" } else { title }
            ),
            RetrievalRecipe::Nomic15 => format!("search_document: {title}\n{text}"),
            RetrievalRecipe::Plain => format!("{title}\n{text}"),
        }
    }

    async fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, AppError> {
        let endpoint = embeddings::resolve_endpoint(&self.config.base_url);
        let url = reqwest::Url::parse(&endpoint)
            .map_err(|_| AppError::message("invalid local endpoint"))?;
        if url.scheme() != "http"
            || url.host_str() != Some("127.0.0.1")
            || self.dim == 0
            || self.dim > 16_384
        {
            return Err(AppError::message(
                "semantic index requires a managed local embedding model",
            ));
        }
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(90))
            .build()
            .map_err(|_| AppError::message("local embedding client unavailable"))?;
        let mut vectors = embeddings::embed_batch(
            &client,
            &endpoint,
            self.config.api_key.as_deref(),
            &self.config.model,
            texts,
        )
        .await
        .map_err(|_| {
            AppError::domain(
                "paper_semantic_embedding_failed",
                "local semantic embedding batch failed",
            )
        })?;
        for vector in &mut vectors {
            if vector.len() != self.dim
                || vector.iter().any(|x| !x.is_finite())
                || !vector.iter().any(|x| *x != 0.0)
            {
                return Err(AppError::domain(
                    "paper_semantic_invalid_vector",
                    "invalid local semantic embedding vector",
                ));
            }
            let norm = vector
                .iter()
                .map(|&x| f64::from(x).powi(2))
                .sum::<f64>()
                .sqrt();
            for value in vector {
                *value = (f64::from(*value) / norm) as f32;
            }
        }
        Ok(vectors)
    }
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RebuildReport {
    pub indexed: usize,
    pub reused: usize,
    pub next_offset: usize,
    pub has_more: bool,
    pub fragments: usize,
    pub skipped: usize,
    pub failed: usize,
    pub dimension: usize,
}

#[derive(Debug, Serialize)]
pub struct IndexStatus {
    pub documents: usize,
    pub fragments: usize,
}

#[derive(Debug, Serialize)]
pub struct SearchHit {
    pub path: String,
    pub line: usize,
    pub ordinal: usize,
    pub score: f32,
}

pub fn status(vault: &Path, profile: Option<&str>) -> Result<IndexStatus, AppError> {
    let vault = vault.canonicalize()?;
    require_local_catalog(&vault)?;
    if !catalog_db_path(&vault).is_file() {
        return Ok(IndexStatus {
            documents: 0,
            fragments: 0,
        });
    }
    with_catalog(&vault, |conn| {
        let exists: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='paper_semantic_passage')", [], |row| row.get(0))?;
        if !exists {
            return Ok(IndexStatus {
                documents: 0,
                fragments: 0,
            });
        }
        Ok(conn.query_row(
            "SELECT COUNT(DISTINCT paper_id), COUNT(*) FROM paper_semantic_passage WHERE ?1 IS NULL OR profile = ?1",
            [profile], |row| Ok(IndexStatus { documents: row.get(0)?, fragments: row.get(1)? }),
        )?)
    })
}

fn require_local_catalog(vault: &Path) -> Result<(), AppError> {
    let catalog = catalog_db_path(vault);
    let managed = vault.join(".agentero");
    let lock = managed.join("paper-semantic.lock");
    for path in [managed, catalog, lock] {
        match std::fs::symlink_metadata(&path) {
            Ok(_) if path.canonicalize()? != path => {
                return Err(AppError::message(
                    "semantic index requires a local Vault catalog",
                ))
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn body(vault: &Path, paper_path: &str, title: &str) -> Option<(String, String)> {
    if !paper_path.starts_with("papers/") {
        return None;
    }
    let rel = crate::fs::sanitize_vault_rel(paper_path).ok()?;
    if rel.split('/').any(|part| part.starts_with('.')) {
        return None;
    }
    let path = rel
        .split('/')
        .fold(vault.to_path_buf(), |path, part| path.join(part))
        .join("PAPER.md");
    let resolved = path.canonicalize().ok()?;
    if resolved != path || !resolved.starts_with(vault) || !resolved.is_file() {
        return None;
    }
    let mut text = String::new();
    std::fs::File::open(&resolved)
        .ok()?
        .take(MAX_BODY_BYTES + 1)
        .read_to_string(&mut text)
        .ok()?;
    if text.len() as u64 > MAX_BODY_BYTES {
        return None;
    }
    let mut hash = Sha256::new();
    if let Some(pdf) = super::super::capabilities::find_local_pdf(resolved.parent()?) {
        let canonical_pdf = pdf.canonicalize().ok()?;
        if canonical_pdf != pdf || !canonical_pdf.starts_with(vault) {
            return None;
        }
        let meta = canonical_pdf.metadata().ok()?;
        let modified = meta.modified().ok()?;
        if modified > resolved.metadata().ok()?.modified().ok()? {
            return None;
        }
        let stamp = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
        hash.update(meta.len().to_le_bytes());
        hash.update(stamp.as_nanos().to_le_bytes());
    }
    hash.update(title.as_bytes());
    hash.update([0]);
    hash.update(text.as_bytes());
    Some((text, hex::encode(hash.finalize())))
}

fn passages(body: &str) -> Vec<(usize, String)> {
    let mut chunks = Vec::new();
    let mut seen = HashSet::new();
    let mut text = String::new();
    let mut len = 0;
    let mut start = 1;
    let mut push = |line, value: &mut String| {
        let chunk = std::mem::take(value);
        let chunk = chunk.trim();
        if !chunk.is_empty() && seen.insert(Sha256::digest(chunk.as_bytes())) {
            chunks.push((line, chunk.to_owned()));
        }
    };
    for (index, line) in body.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || len + line.chars().count() > CHUNK_CHARS {
            push(start, &mut text);
            len = 0;
        }
        if line.is_empty() {
            continue;
        }
        if len == 0 {
            start = index + 1;
        }
        for ch in line.chars() {
            if len >= CHUNK_CHARS {
                push(start, &mut text);
                len = 0;
                start = index + 1;
            }
            text.push(ch);
            len += 1;
        }
        text.push(' ');
        len += 1;
    }
    push(start, &mut text);
    chunks.truncate(256);
    chunks
}

/// Process at most 50 Catalog entries in path order, committing one paper at a time.
pub async fn rebuild(
    vault: &Path,
    model: &SemanticModel,
    prefix: &str,
    offset: usize,
    limit: usize,
    force: bool,
) -> Result<RebuildReport, AppError> {
    let vault = vault.canonicalize()?;
    let prefix = crate::fs::sanitize_vault_rel(prefix).map_err(AppError::message)?;
    if prefix != "papers" && !prefix.starts_with("papers/") {
        return Err(AppError::domain(
            "paper_semantic_invalid_scope",
            "index scope must be under papers",
        ));
    }
    let prefix_dir = format!("{prefix}/");
    if prefix.split('/').any(|part| part.starts_with('.')) {
        return Err(AppError::domain(
            "paper_semantic_invalid_scope",
            "invalid semantic index scope",
        ));
    }
    require_local_catalog(&vault)?;
    let lock_target = vault.join(".agentero").join("paper-semantic");
    let _lock = crate::fs::SidecarLock::try_acquire(&lock_target).map_err(|_| {
        AppError::domain(
            "paper_semantic_index_locked",
            "semantic index rebuild is already running or the vault is not writable",
        )
    })?;
    let profile = model.profile();
    let mut records = papers::list_all_unique_by_id(&vault)?;
    records.retain(|row| row.path == prefix || row.path.starts_with(&prefix_dir));
    records.sort_by(|a, b| a.path.cmp(&b.path));
    with_catalog(&vault, |conn| {
        conn.execute(CREATE, [])?;
        Ok(())
    })?;
    let limit = limit.clamp(1, 50);
    let mut report = RebuildReport {
        dimension: model.dim,
        next_offset: offset,
        has_more: records.len() > offset.saturating_add(limit),
        ..Default::default()
    };
    for row in records.into_iter().skip(offset).take(limit) {
        report.next_offset += 1;
        let Some((text, hash)) = body(&vault, &row.path, &row.title) else {
            report.skipped += 1;
            continue;
        };
        let existing = with_catalog(&vault, |conn| {
            Ok(conn.query_row(
            "SELECT COUNT(*) FROM paper_semantic_passage WHERE profile=?1 AND paper_id=?2 AND body_hash=?3 AND paper_path=?4",
            params![profile, row.id, hash, row.path], |row| row.get::<_, usize>(0),
        )?)
        })?;
        if !force && existing > 0 {
            report.reused += 1;
            report.fragments += existing;
            continue;
        }
        let chunks = passages(&text);
        if chunks.is_empty() {
            report.skipped += 1;
            continue;
        }
        let mut vectors = Vec::with_capacity(chunks.len());
        for batch in chunks.chunks(4) {
            let inputs = batch
                .iter()
                .map(|(_, text)| model.document(&row.title, text))
                .collect::<Vec<_>>();
            match model.embed(&inputs).await {
                Ok(result) => vectors.extend(result),
                Err(_) => {
                    report.failed += 1;
                    break;
                }
            }
        }
        if vectors.len() != chunks.len() {
            continue;
        }
        if body(&vault, &row.path, &row.title).is_none_or(|(_, current)| current != hash) {
            report.skipped += 1;
            continue;
        }
        with_catalog(&vault, |conn| {
            let tx = conn.unchecked_transaction()?;
            tx.execute(
                "DELETE FROM paper_semantic_passage WHERE profile=?1 AND paper_id=?2",
                params![profile, row.id],
            )?;
            for (ordinal, ((line, _), vector)) in chunks.iter().zip(vectors).enumerate() {
                let bytes = vector
                    .into_iter()
                    .flat_map(f32::to_le_bytes)
                    .collect::<Vec<_>>();
                tx.execute(
                    "INSERT INTO paper_semantic_passage VALUES(?1,?2,?3,?4,?5,?6,?7)",
                    params![profile, row.id, row.path, hash, ordinal, line, bytes],
                )?;
            }
            tx.commit()?;
            Ok(())
        })?;
        report.indexed += 1;
        report.fragments += chunks.len();
    }
    log::info!(target: "agentero::embedding", "paper semantic rebuild indexed={} reused={} skipped={} failed={} fragments={} dimension={} next_offset={}", report.indexed, report.reused, report.skipped, report.failed, report.fragments, report.dimension, report.next_offset);
    Ok(report)
}

pub async fn query(
    vault: &Path,
    model: &SemanticModel,
    text: &str,
    top_k: usize,
) -> Result<Vec<SearchHit>, AppError> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > CHUNK_CHARS {
        return Err(AppError::domain(
            "paper_semantic_invalid_query",
            "invalid semantic search query",
        ));
    }
    let vault = vault.canonicalize()?;
    let profile = model.profile();
    if status(&vault, Some(&profile))?.fragments == 0 {
        return Ok(Vec::new());
    }
    let prompt = match model.recipe() {
        RetrievalRecipe::Gemma2 => format!("task: search result | query: {text}"),
        RetrievalRecipe::Nomic15 => format!("search_query: {text}"),
        RetrievalRecipe::Plain => text.to_owned(),
    };
    let vector = model
        .embed(&[prompt])
        .await?
        .pop()
        .ok_or_else(|| AppError::message("missing query vector"))?;
    tokio::task::spawn_blocking(move || rank(&vault, &profile, &vector, top_k))
        .await
        .map_err(|_| AppError::message("semantic search worker failed"))?
}

fn rank(
    vault: &Path,
    profile: &str,
    vector: &[f32],
    top_k: usize,
) -> Result<Vec<SearchHit>, AppError> {
    let records = papers::list_all_unique_by_id(vault)?
        .into_iter()
        .map(|row| (row.path, (row.id, row.title)))
        .collect::<HashMap<_, _>>();
    let mut scored = {
        let conn = rusqlite::Connection::open_with_flags(
            catalog_db_path(vault),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        let mut stmt = conn.prepare("SELECT paper_id, paper_path, body_hash, line, vector, ordinal FROM paper_semantic_passage WHERE profile=?1")?;
        let mut rows = stmt.query([profile])?;
        let mut scored = Vec::new();
        while let Some(row) = rows.next()? {
            let bytes: Vec<u8> = row.get(4)?;
            if bytes.len() != vector.len() * 4 {
                continue;
            }
            let score = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .zip(vector)
                .map(|(bytes, v)| f32::from_le_bytes(*bytes) * v)
                .sum::<f32>();
            if score.is_finite() {
                scored.push((
                    score,
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, usize>(3)?,
                    row.get::<_, usize>(5)?,
                ));
            }
        }
        scored
    };
    scored.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| a.2.cmp(&b.2))
            .then_with(|| a.4.cmp(&b.4))
            .then_with(|| a.5.cmp(&b.5))
    });
    let mut checked = HashMap::new();
    let mut hits = Vec::new();
    for (score, id, path, hash, line, ordinal) in scored {
        let Some((current_id, title)) = records.get(&path) else {
            continue;
        };
        if current_id != &id {
            continue;
        }
        let current = checked
            .entry(path.clone())
            .or_insert_with(|| body(vault, &path, title).map(|(_, hash)| hash));
        if current.as_ref() == Some(&hash) {
            hits.push(SearchHit {
                path: format!("{path}/PAPER.md"),
                line,
                ordinal,
                score,
            });
        }
        if hits.len() == top_k.clamp(1, 30) {
            break;
        }
    }
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

    #[test]
    fn passages_bound_unicode_and_keep_line_provenance() {
        let long = format!(
            "{}{}{}",
            "研".repeat(850),
            "究".repeat(850),
            "論".repeat(100)
        );
        let chunks = passages(&format!("Intro\n\nIntro\n\n{long}"));
        assert_eq!(chunks[0], (1, "Intro".to_owned()));
        assert_eq!(chunks.len(), 4);
        assert!(chunks[1..]
            .iter()
            .all(|(line, text)| *line == 5 && text.chars().count() <= CHUNK_CHARS));
    }

    #[tokio::test]
    async fn catalog_roundtrip_reuses_only_current_source_and_profile() {
        let vault = tempfile::tempdir().unwrap();
        let path = vault.path().join("papers").join("fixture");
        std::fs::create_dir_all(&path).unwrap();
        let md = path.join("PAPER.md");
        std::fs::write(&md, "\n\nVision representation 中文测试").unwrap();
        papers::upsert_paper(
            vault.path(),
            &papers::PaperRecord::local_pdf("fixture".into(), "Fixture".into())
                .at_path("papers/fixture"),
        )
        .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for is_query in [false, true, true, false] {
                let (socket, _) = listener.accept().await.unwrap();
                let mut socket = BufReader::new(socket);
                let mut len = 0;
                loop {
                    let mut line = String::new();
                    assert!(socket.read_line(&mut line).await.unwrap() > 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = value.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; len];
                socket.read_exact(&mut body).await.unwrap();
                let input: serde_json::Value = serde_json::from_slice(&body).unwrap();
                let prompt = input["input"][0].as_str().unwrap();
                assert!(prompt.starts_with(if is_query {
                    "task: search result | query: "
                } else {
                    "title: Fixture | text: "
                }));
                let response = if is_query || prompt.contains("Vision") {
                    r#"{"data":[{"index":0,"embedding":[1.0,0.0]}]}"#
                } else {
                    r#"{"data":[{"index":0,"embedding":[0.0,1.0]}]}"#
                };
                socket.get_mut().write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}", response.len()).as_bytes()).await.unwrap();
            }
        });
        let mut model = SemanticModel {
            config: EmbeddingConfig {
                base_url: format!("http://{addr}/v1"),
                api_key: None,
                model: "fixture".into(),
            },
            identity: format!(
                "local-llama.cpp-{}-{GEMMA2_Q8_SHA256}-none-2",
                super::super::local_embedding::RUNTIME_RELEASE
            ),
            dim: 2,
        };
        let root = vault.path();
        let first = rebuild(root, &model, "papers", 0, 10, false).await.unwrap();
        assert_eq!((first.indexed, first.fragments, first.dimension), (1, 1, 2));
        crate::features::paper::catalog::evict_catalog_conn(root);
        let second = rebuild(root, &model, "papers", 0, 10, false).await.unwrap();
        assert_eq!((second.indexed, second.reused), (0, 1));
        let hits = query(root, &model, "视觉表示", 10).await.unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(
            (&*hits[0].path, hits[0].line, hits[0].score),
            ("papers/fixture/PAPER.md", 3, 1.0)
        );
        model.dim = 3;
        assert!(query(root, &model, "视觉表示", 10)
            .await
            .unwrap()
            .is_empty());
        model.dim = 2;
        std::fs::write(md, "Unrelated material").unwrap();
        assert!(query(root, &model, "视觉表示", 10)
            .await
            .unwrap()
            .is_empty());
        assert_eq!(
            rebuild(root, &model, "papers", 0, 10, false)
                .await
                .unwrap()
                .indexed,
            1
        );
        server.await.unwrap();
    }
}
