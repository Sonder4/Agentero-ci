//! Bridge RPCs for remote writing clients (tablet / phone).
//!
//! A paired device opens a writing project on this Host, edits its sources
//! with version checks, asks the Host to compile and pulls the PDF back with
//! the generic `bridge_read_bytes` chunk reader. Every path on the wire is
//! Vault-relative and must stay under the `thesis/` shelf.
//! Contract: `docs/backend/writing-remote.md`.

use crate::core::error::{ApiResult, AppError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Digest;
use std::collections::{HashSet, VecDeque};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;
use tauri::{AppHandle, Manager};

#[path = "remote_compile.rs"]
pub(crate) mod compile;

/// Vault folder that holds writing projects.
pub const SHELF: &str = "thesis";
/// Host events forwarded to the device that enqueued the compile job.
pub const FORWARDED_EVENTS: [&str; 2] = ["compile:log", "compile:finished"];

const MAX_TEXT_BYTES: u64 = 8 * 1024 * 1024;
const MAX_TREE_ENTRIES: usize = 5_000;
const DEFAULT_TREE_DEPTH: usize = 8;
const MAX_TREE_DEPTH: usize = 16;
const OPERATION_CACHE: usize = 256;
const DEFAULT_ENGINE: &str = "xelatex";
const ENGINES: [&str; 3] = ["pdflatex", "xelatex", "lualatex"];
const MANIFEST: &str = "agentero.project.json";

/// Serializes remote writes and remembers recent `operationId`s so a retry
/// after a path switch gets the first answer instead of a false conflict.
static WRITES: Mutex<VecDeque<(PathBuf, String, WriteOutcome)>> = Mutex::new(VecDeque::new());

fn fail(code: &'static str, message: impl Into<String>) -> AppError {
    AppError::Domain {
        code,
        message: message.into(),
    }
}

fn to_value<T: Serialize>(value: T) -> Result<Value, AppError> {
    serde_json::to_value(value).map_err(AppError::from)
}

// ---------------------------------------------------------------------------
// Dispatch

/// Entry point for every `writing_*` Bridge RPC. The Host has already
/// rejected unauthenticated devices before calling this.
pub async fn dispatch(
    app: &AppHandle,
    vault_root: &Path,
    method: &str,
    params: Value,
) -> Result<Value, AppError> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct PathParams {
        path: String,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct TreeParams {
        root_path: String,
        #[serde(default)]
        depth: Option<usize>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct InspectParams {
        tex_path: String,
        build: Option<compile::BuildOptions>,
        #[serde(default)]
        root_path: Option<String>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct RootParams {
        root_path: String,
        build: Option<compile::BuildOptions>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct JobParams {
        job_id: String,
    }

    match method {
        "writing_project_list" => to_value(list_projects(vault_root)?),
        "writing_tree_list" => {
            let args: TreeParams = serde_json::from_value(params)?;
            to_value(list_tree(vault_root, &args.root_path, args.depth)?)
        }
        "writing_file_read" => {
            let args: PathParams = serde_json::from_value(params)?;
            to_value(read_text(vault_root, &args.path)?)
        }
        "writing_file_write" => to_value(write_if_version(
            vault_root,
            serde_json::from_value(params)?,
        )?),
        "writing_project_inspect" => {
            let args: InspectParams = serde_json::from_value(params)?;
            project_inspect(
                vault_root,
                &args.tex_path,
                args.root_path.as_deref(),
                args.build,
            )
            .await
        }
        "writing_build_artifacts" => {
            let args: RootParams = serde_json::from_value(params)?;
            build_artifacts(vault_root, &args.root_path, args.build).await
        }
        "writing_compile_enqueue" => {
            compile_enqueue(app, vault_root, serde_json::from_value(params)?).await
        }
        "writing_compile_cancel" => {
            let args: JobParams = serde_json::from_value(params)?;
            compile_cancel(app, vault_root, args.job_id).await
        }
        "writing_compile_status" => {
            let args: JobParams = serde_json::from_value(params)?;
            compile::status(
                app.state::<crate::features::jobs::JobCenter>().inner(),
                vault_root,
                &args.job_id,
            )
            .await
        }
        "writing_pdf_info" => {
            let args: PathParams = serde_json::from_value(params)?;
            to_value(pdf_info(vault_root, &args.path)?)
        }
        _ => Err(AppError::message("Bridge RPC method is not allowed")),
    }
}

// ---------------------------------------------------------------------------
// Paths

/// Resolve a Vault-relative path under `thesis/`. Returns the real path and
/// the normalized wire form (`/`-separated). Absolute paths, `..`, drive
/// prefixes and links that leave the shelf are rejected.
fn resolve(vault_root: &Path, value: &str, for_write: bool) -> Result<(PathBuf, String), AppError> {
    let wire = value.trim().replace('\\', "/");
    let mut parts = Vec::new();
    for component in Path::new(&wire).components() {
        match component {
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            Component::CurDir => {}
            _ => {
                return Err(fail(
                    "writing_path_invalid",
                    "writing paths must be Vault-relative and must not contain `..`",
                ))
            }
        }
    }
    if parts.first().map(String::as_str) != Some(SHELF) {
        return Err(fail(
            "writing_path_invalid",
            "writing paths must stay under thesis/",
        ));
    }
    let rel = parts.join("/");
    let root = vault_root.canonicalize()?;
    let candidate = parts
        .iter()
        .fold(root.clone(), |path, part| path.join(part));
    let resolved = if for_write {
        if candidate
            .symlink_metadata()
            .is_ok_and(|meta| meta.file_type().is_symlink())
        {
            return Err(fail("writing_path_invalid", "cannot write through a link"));
        }
        let parent = candidate
            .parent()
            .ok_or_else(|| fail("writing_path_invalid", "path has no parent"))?
            .canonicalize()
            .map_err(|_| fail("writing_not_found", "parent folder does not exist"))?;
        let name = candidate
            .file_name()
            .ok_or_else(|| fail("writing_path_invalid", "path has no file name"))?;
        parent.join(name)
    } else {
        candidate
            .canonicalize()
            .map_err(|_| fail("writing_not_found", format!("{rel} does not exist")))?
    };
    if !resolved.starts_with(root.join(SHELF)) {
        return Err(fail("writing_path_invalid", "path escapes thesis/"));
    }
    Ok((resolved, rel))
}

/// The same file spelled from the Host's own Vault path, so compile jobs and
/// `compile:finished` use the spelling the desktop UI already knows.
fn host_spelling(vault_root: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .fold(vault_root.to_path_buf(), |path, part| path.join(part))
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Map Host absolute paths back to the wire form. Paths outside the Vault map
/// to `None` and never leave the Host.
struct Relativizer {
    raw: PathBuf,
    canonical: Option<PathBuf>,
}

impl Relativizer {
    fn new(vault_root: &Path) -> Self {
        Self {
            raw: vault_root.to_path_buf(),
            canonical: vault_root.canonicalize().ok(),
        }
    }

    fn path(&self, value: &str) -> Option<String> {
        if value.trim().is_empty() {
            return None;
        }
        let path = Path::new(value);
        if let Ok(rest) = path.strip_prefix(&self.raw) {
            return join_relative(rest);
        }
        let canonical = self.canonical.as_ref()?;
        if let Ok(rest) = path.strip_prefix(canonical) {
            return join_relative(rest);
        }
        let real = path.canonicalize().ok()?;
        join_relative(real.strip_prefix(canonical).ok()?)
    }

    fn value(&self, value: Option<&Value>) -> Value {
        value
            .and_then(Value::as_str)
            .and_then(|path| self.path(path))
            .map_or(Value::Null, Value::String)
    }

    fn list(&self, values: &[String]) -> Vec<String> {
        values.iter().filter_map(|value| self.path(value)).collect()
    }
}

fn join_relative(path: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

// ---------------------------------------------------------------------------
// Projects and tree

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WritingProject {
    pub path: String,
    pub name: String,
    pub main_file: Option<String>,
}

pub fn list_projects(vault_root: &Path) -> Result<Vec<WritingProject>, AppError> {
    let shelf = vault_root.canonicalize()?.join(SHELF);
    if !shelf.is_dir() {
        return Ok(Vec::new());
    }
    let mut projects = Vec::new();
    for entry in fs::read_dir(&shelf)?.flatten() {
        let path = entry.path();
        let Ok(meta) = path.symlink_metadata() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if !meta.is_dir() || meta.file_type().is_symlink() || is_skipped(&name) {
            continue;
        }
        projects.push(WritingProject {
            path: format!("{SHELF}/{name}"),
            main_file: main_file(&path).map(|main| format!("{SHELF}/{name}/{main}")),
            name,
        });
    }
    projects.sort_by(|a, b| a.name.cmp(&b.name));
    // Older vaults keep one project directly in thesis/.
    if projects.is_empty() && shelf.join("main.tex").is_file() {
        projects.push(WritingProject {
            path: SHELF.to_string(),
            name: SHELF.to_string(),
            main_file: Some(format!("{SHELF}/main.tex")),
        });
    }
    Ok(projects)
}

fn main_file(project: &Path) -> Option<String> {
    let declared = fs::read(project.join(MANIFEST))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .filter(|config| config["schemaVersion"] == 1)
        .and_then(|config| config["mainFile"].as_str().map(str::to_string))
        .filter(|main| {
            Path::new(main)
                .components()
                .all(|component| matches!(component, Component::Normal(_)))
        });
    declared.or_else(|| {
        project
            .join("main.tex")
            .is_file()
            .then(|| "main.tex".to_string())
    })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeEntry {
    pub path: String,
    pub kind: &'static str,
    pub size: u64,
    pub modified_at: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeListing {
    pub root_path: String,
    pub entries: Vec<TreeEntry>,
    pub truncated: bool,
}

pub fn list_tree(
    vault_root: &Path,
    root_path: &str,
    depth: Option<usize>,
) -> Result<TreeListing, AppError> {
    let (dir, rel) = resolve(vault_root, root_path, false)?;
    if !dir.is_dir() {
        return Err(fail("writing_path_invalid", "rootPath must be a folder"));
    }
    let shelf = vault_root.canonicalize()?.join(SHELF);
    let depth = depth.unwrap_or(DEFAULT_TREE_DEPTH).clamp(1, MAX_TREE_DEPTH);
    let mut entries = Vec::new();
    let mut truncated = false;
    walk(&dir, &rel, 1, depth, &shelf, &mut entries, &mut truncated);
    Ok(TreeListing {
        root_path: rel,
        entries,
        truncated,
    })
}

fn walk(
    dir: &Path,
    rel: &str,
    level: usize,
    depth: usize,
    shelf: &Path,
    entries: &mut Vec<TreeEntry>,
    truncated: &mut bool,
) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<_> = read.flatten().collect();
    children.sort_by_key(|entry| entry.file_name());
    for child in children {
        if entries.len() >= MAX_TREE_ENTRIES {
            *truncated = true;
            return;
        }
        let name = child.file_name().to_string_lossy().into_owned();
        if is_skipped(&name) {
            continue;
        }
        let path = child.path();
        let Ok(meta) = path.symlink_metadata() else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let child_rel = format!("{rel}/{name}");
        if meta.is_dir() {
            if is_skipped_dir(&name)
                || !path
                    .canonicalize()
                    .is_ok_and(|real| real.starts_with(shelf))
            {
                continue;
            }
            entries.push(TreeEntry {
                path: child_rel.clone(),
                kind: "dir",
                size: 0,
                modified_at: modified_ms(&meta),
            });
            if level < depth {
                walk(
                    &path,
                    &child_rel,
                    level + 1,
                    depth,
                    shelf,
                    entries,
                    truncated,
                );
            }
        } else if meta.is_file() && !is_build_output(&name) {
            entries.push(TreeEntry {
                path: child_rel,
                kind: "file",
                size: meta.len(),
                modified_at: modified_ms(&meta),
            });
        }
    }
}

fn is_skipped(name: &str) -> bool {
    name.starts_with('.') || name.ends_with(".tmp") || name.contains(".agentero-rename-")
}

fn is_skipped_dir(name: &str) -> bool {
    matches!(name, "node_modules" | "__pycache__") || name.starts_with("_minted")
}

fn is_build_output(name: &str) -> bool {
    const SUFFIXES: [&str; 20] = [
        ".aux",
        ".log",
        ".fls",
        ".fdb_latexmk",
        ".synctex.gz",
        ".synctex",
        ".synctex(busy)",
        ".xdv",
        ".out",
        ".toc",
        ".lof",
        ".lot",
        ".bcf",
        ".run.xml",
        ".blg",
        ".nav",
        ".snm",
        ".vrb",
        ".ilg",
        ".ind",
    ];
    let lower = name.to_ascii_lowercase();
    SUFFIXES.iter().any(|suffix| lower.ends_with(suffix))
}

// ---------------------------------------------------------------------------
// Versioned read / write

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextFile {
    pub path: String,
    pub content: String,
    pub sha256: String,
    pub size: u64,
    pub modified_at: u64,
}

pub fn read_text(vault_root: &Path, path: &str) -> Result<TextFile, AppError> {
    let (file, rel) = resolve(vault_root, path, false)?;
    read_resolved_text(&file, rel)
}

pub(crate) fn read_resolved_text(file: &Path, rel: String) -> Result<TextFile, AppError> {
    let mut file = fs::File::open(file)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(fail("writing_path_invalid", "path must identify a file"));
    }
    if meta.len() > MAX_TEXT_BYTES {
        return Err(fail("writing_too_large", "file is larger than 8 MiB"));
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(MAX_TEXT_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_TEXT_BYTES {
        return Err(fail("writing_too_large", "file is larger than 8 MiB"));
    }
    let size = bytes.len() as u64;
    let sha256 = sha256_hex(&bytes);
    let content =
        String::from_utf8(bytes).map_err(|_| fail("writing_not_text", "file is not UTF-8 text"))?;
    Ok(TextFile {
        path: rel,
        content,
        sha256,
        size,
        modified_at: modified_ms(&meta),
    })
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteArgs {
    pub path: String,
    pub content: String,
    /// SHA-256 the client last read. `None` means "create; the file must not exist".
    #[serde(default)]
    pub base_sha256: Option<String>,
    #[serde(default)]
    pub operation_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum WriteOutcome {
    #[serde(rename_all = "camelCase")]
    Written {
        path: String,
        sha256: String,
        size: u64,
        modified_at: u64,
    },
    #[serde(rename_all = "camelCase")]
    Conflict {
        path: String,
        /// `None` when the file does not exist.
        current_sha256: Option<String>,
        /// `None` when missing, not UTF-8 or larger than 8 MiB.
        current_content: Option<String>,
    },
}

/// Compare-and-swap write. Matching base → atomic replace; otherwise the disk
/// stays untouched and the current version comes back as a conflict.
pub fn write_if_version(vault_root: &Path, args: WriteArgs) -> Result<WriteOutcome, AppError> {
    write_versioned(vault_root, args, resolve)
}

pub(crate) fn write_versioned(
    vault_root: &Path,
    args: WriteArgs,
    resolve: impl FnOnce(&Path, &str, bool) -> Result<(PathBuf, String), AppError>,
) -> Result<WriteOutcome, AppError> {
    let (file, rel) = resolve(vault_root, &args.path, true)?;
    write_versioned_bytes(
        &file,
        rel,
        args.content.as_bytes(),
        args.base_sha256.as_deref(),
        args.operation_id.as_deref(),
    )
}

pub(crate) fn write_versioned_bytes(
    file: &Path,
    rel: String,
    bytes: &[u8],
    expected: Option<&str>,
    operation_id: Option<&str>,
) -> Result<WriteOutcome, AppError> {
    if bytes.len() as u64 > MAX_TEXT_BYTES {
        return Err(fail("writing_too_large", "content is larger than 8 MiB"));
    }
    let base = expected.map(|sha| sha.trim().to_ascii_lowercase());
    if base
        .as_deref()
        .is_some_and(|sha| sha.len() != 64 || !sha.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        return Err(fail(
            "writing_invalid_params",
            "baseSha256 must be a hex SHA-256",
        ));
    }
    let operation = operation_id
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    if file.is_dir() {
        return Err(fail("writing_path_invalid", "path must identify a file"));
    }

    let mut recent = WRITES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(id) = &operation {
        if let Some((_, _, outcome)) = recent
            .iter()
            .find(|(path, seen, _)| path == file && seen == id)
        {
            return Ok(outcome.clone());
        }
    }

    match fs::metadata(file) {
        Ok(metadata) if metadata.len() > MAX_TEXT_BYTES => {
            return Err(fail(
                "writing_too_large",
                "existing file is larger than 8 MiB",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let current = match fs::read(file) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let current_sha = current.as_deref().map(sha256_hex);
    if current_sha != base {
        let current_content = current
            .filter(|bytes| bytes.len() as u64 <= MAX_TEXT_BYTES)
            .and_then(|bytes| String::from_utf8(bytes).ok());
        return Ok(WriteOutcome::Conflict {
            path: rel,
            current_sha256: current_sha,
            current_content,
        });
    }

    let sha256 = sha256_hex(bytes);
    // Same bytes: skip the write so the desktop watcher sees nothing.
    if current_sha.as_deref() != Some(sha256.as_str()) {
        let opts = agentero_core::fs::AtomicOpts {
            temp_name: Some(temp_name(file)),
            ..Default::default()
        };
        agentero_core::fs::atomic_write_with(file, bytes, &opts)?;
    }
    let meta = fs::metadata(file)?;
    let outcome = WriteOutcome::Written {
        path: rel,
        sha256,
        size: meta.len(),
        modified_at: modified_ms(&meta),
    };
    if let Some(id) = operation {
        recent.push_back((file.to_path_buf(), id, outcome.clone()));
        while recent.len() > OPERATION_CACHE {
            recent.pop_front();
        }
    }
    Ok(outcome)
}

/// Sibling temp name carrying the watcher's `.agentero-rename-` marker, so the
/// replace reads as a content change of the target rather than a rename.
fn temp_name(file: &Path) -> String {
    let name = file
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("source");
    format!(".{name}.agentero-rename-{}.tmp", uuid::Uuid::new_v4())
}

// ---------------------------------------------------------------------------
// PDF

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileVersion {
    pub path: String,
    pub size: u64,
    pub modified_at: u64,
    pub sha256: String,
}

/// Same shape as `bridge_paper_pdf_info`; download with `bridge_read_bytes`.
pub fn pdf_info(vault_root: &Path, path: &str) -> Result<FileVersion, AppError> {
    let (file, rel) = resolve(vault_root, path, false)?;
    let is_pdf = file
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"));
    if !file.is_file() || !is_pdf {
        return Err(fail(
            "writing_path_invalid",
            "path must identify a PDF file",
        ));
    }
    let meta = fs::metadata(&file)?;
    let mut source = fs::File::open(&file)?;
    let mut hasher = sha2::Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = source.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        Digest::update(&mut hasher, &buffer[..count]);
    }
    Ok(FileVersion {
        path: rel,
        size: meta.len(),
        modified_at: modified_ms(&meta),
        sha256: hex::encode(Digest::finalize(hasher)),
    })
}

// ---------------------------------------------------------------------------
// Compile

fn api_data<T>(result: ApiResult<T>) -> Result<T, AppError> {
    if result.ok {
        return result
            .data
            .ok_or_else(|| fail("writing_compile_failed", "Host returned no data"));
    }
    Err(fail(
        "writing_compile_failed",
        result
            .error
            .map(|error| error.message)
            .unwrap_or_else(|| "compile request failed".to_string()),
    ))
}

async fn project_inspect(
    vault_root: &Path,
    tex_path: &str,
    root_path: Option<&str>,
    build: Option<compile::BuildOptions>,
) -> Result<Value, AppError> {
    let (_, tex) = resolve(vault_root, tex_path, false)?;
    let root = root_path
        .map(|root| resolve(vault_root, root, false))
        .transpose()?
        .map(|(_, rel)| path_string(&host_spelling(vault_root, &rel)));
    let source = host_spelling(vault_root, &tex);
    let build = build
        .map(|build| {
            compile::options(
                vault_root,
                root.as_deref().map_or(source.as_path(), Path::new),
                build,
            )
        })
        .transpose()?;
    let info = api_data(
        crate::features::compile::project::latex_project_inspect(
            path_string(&source),
            path_string(vault_root),
            root,
            build,
        )
        .await,
    )?;
    let rel = Relativizer::new(vault_root);
    Ok(json!({
        "rootPath": rel.path(&info.root_path),
        "candidates": rel.list(&info.candidates),
        "texFiles": rel.list(&info.tex_files),
        "bibFiles": rel.list(&info.bib_files),
        "dependencies": rel.list(&info.dependencies),
    }))
}

async fn build_artifacts(
    vault_root: &Path,
    root_path: &str,
    build: Option<compile::BuildOptions>,
) -> Result<Value, AppError> {
    let (_, root) = resolve(vault_root, root_path, false)?;
    let root = host_spelling(vault_root, &root);
    let build = build
        .map(|build| compile::options(vault_root, &root, build))
        .transpose()?;
    let artifacts = api_data(
        crate::features::compile::types::latex_build_artifacts(path_string(&root), build).await,
    )?;
    let rel = Relativizer::new(vault_root);
    Ok(json!({
        "pdfPath": rel.path(&artifacts.pdf_path),
        "logPath": rel.path(&artifacts.log_path),
        "synctexPath": rel.path(&artifacts.synctex_path),
        "flsPath": rel.path(&artifacts.fls_path),
        "outDir": rel.path(&artifacts.out_dir),
        "auxDir": rel.path(&artifacts.aux_dir),
    }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompileArgs {
    pub tex_path: String,
    #[serde(default)]
    pub engine: Option<String>,
    #[serde(default)]
    pub force: bool,
    build: Option<compile::BuildOptions>,
}

async fn compile_enqueue(
    app: &AppHandle,
    vault_root: &Path,
    args: CompileArgs,
) -> Result<Value, AppError> {
    use crate::features::jobs::commands::{job_latex_compile_enqueue, JobLatexCompileEnqueueArgs};
    use crate::features::jobs::JobCenter;

    let (_, tex) = resolve(vault_root, &args.tex_path, false)?;
    if !tex.to_ascii_lowercase().ends_with(".tex") {
        return Err(fail("writing_path_invalid", "texPath must be a .tex file"));
    }
    let engine = args
        .engine
        .filter(|engine| !engine.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_ENGINE.to_string());
    if !ENGINES.contains(&engine.as_str()) {
        return Err(fail(
            "writing_invalid_params",
            "engine must be pdflatex, xelatex or lualatex",
        ));
    }
    let source = host_spelling(vault_root, &tex);
    let build = args
        .build
        .map(|build| compile::options(vault_root, &source, build))
        .transpose()?;
    let result = job_latex_compile_enqueue(
        app.clone(),
        app.state::<JobCenter>(),
        JobLatexCompileEnqueueArgs {
            vault_path: path_string(vault_root),
            tex_path: path_string(&source),
            engine,
            lane: None,
            force: args.force || build.as_ref().is_some_and(|build| build.force),
            build,
        },
    )
    .await
    .map_err(|error| fail("writing_compile_failed", error))?;
    let snapshot = api_data(result)?;
    Ok(json!({ "jobId": snapshot.id, "state": snapshot.state, "texPath": tex }))
}

async fn compile_cancel(
    app: &AppHandle,
    vault_root: &Path,
    job_id: String,
) -> Result<Value, AppError> {
    use crate::features::jobs::commands::job_cancel;
    use crate::features::jobs::{JobCenter, JobKind};

    let snapshot = app
        .state::<JobCenter>()
        .snapshot(&job_id)
        .await
        .ok_or_else(|| fail("writing_not_found", "compile job not found"))?;
    let same_vault = vault_root
        .canonicalize()
        .ok()
        .zip(Path::new(&snapshot.vault_path).canonicalize().ok())
        .is_some_and(|(left, right)| left == right);
    if !matches!(snapshot.kind, JobKind::LatexCompile) || !same_vault {
        return Err(fail(
            "writing_not_compile_job",
            "job is not a LaTeX compile of this Vault",
        ));
    }
    let result = job_cancel(app.clone(), app.state::<JobCenter>(), job_id)
        .await
        .map_err(|error| fail("writing_compile_failed", error))?;
    Ok(json!({ "cancelled": api_data(result)? }))
}

// ---------------------------------------------------------------------------
// Events

/// Per-connection compile subscriptions: a device only receives `compile:*`
/// for jobs it enqueued, with paths rewritten to the wire form.
#[derive(Debug, Default)]
pub struct CompileSubscriptions {
    jobs: HashSet<String>,
}

impl CompileSubscriptions {
    /// Record the job id returned by a successful `writing_compile_enqueue`.
    pub fn observe_rpc(&mut self, method: &str, result: &Result<Value, AppError>) {
        if !matches!(method, "writing_compile_enqueue" | "writing_compile_status") {
            return;
        }
        if method == "writing_compile_status"
            && !result
                .as_ref()
                .is_ok_and(|data| matches!(data["state"].as_str(), Some("queued" | "running")))
        {
            return;
        }
        if let Some(job) = result
            .as_ref()
            .ok()
            .and_then(|data| data.get("jobId"))
            .and_then(Value::as_str)
        {
            self.jobs.insert(job.to_string());
        }
    }

    /// Payload to send for a `compile:*` event, or `None` when it belongs to
    /// another client or to the desktop UI.
    pub fn forward(&mut self, vault_root: &Path, name: &str, payload: &Value) -> Option<Value> {
        let job = payload.get("jobId")?.as_str()?.to_string();
        if !self.jobs.contains(&job) {
            return None;
        }
        let rel = Relativizer::new(vault_root);
        match name {
            "compile:log" => Some(json!({
                "jobId": job,
                "rootPath": rel.value(payload.get("rootPath")),
                "line": payload.get("line").cloned().unwrap_or(Value::Null),
            })),
            "compile:finished" => {
                self.jobs.remove(&job);
                Some(finished_payload(vault_root, &rel, &job, payload))
            }
            _ => None,
        }
    }
}

fn finished_payload(vault_root: &Path, rel: &Relativizer, job: &str, payload: &Value) -> Value {
    let success = payload
        .get("success")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let pdf_path = rel.value(payload.get("pdfPath"));
    let pdf = pdf_path
        .as_str()
        .filter(|_| success)
        .and_then(|path| pdf_info(vault_root, path).ok());
    let dependencies: Vec<String> = payload
        .get("dependencies")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .filter_map(|path| rel.path(path))
                .collect()
        })
        .unwrap_or_default();
    let diagnostics: Vec<Value> = payload
        .get("diagnostics")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    let mut item = item.clone();
                    if let Some(object) = item.as_object_mut() {
                        let path = rel.value(object.get("path"));
                        object.insert("path".to_string(), path);
                    }
                    item
                })
                .collect()
        })
        .unwrap_or_default();
    json!({
        "jobId": job,
        "rootPath": rel.value(payload.get("rootPath")),
        "success": success,
        "pdfPath": pdf_path,
        "logPath": rel.value(payload.get("logPath")),
        "synctexPath": rel.value(payload.get("synctexPath")),
        "dependencies": dependencies,
        "diagnostics": diagnostics,
        "pdf": pdf,
    })
}

// ---------------------------------------------------------------------------
// Helpers

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(sha2::Sha256::digest(bytes))
}

fn modified_ms(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "remote_tests.rs"]
mod tests;
