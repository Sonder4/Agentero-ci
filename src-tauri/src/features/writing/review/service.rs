use super::models::{ReviewDecision, ReviewHunk, ReviewSnapshot};
use crate::core::error::AppError;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

/// A review copies the whole project twice; refuse projects this large.
const MAX_FILES: usize = 5_000;
const MAX_BYTES: u64 = 512 * 1024 * 1024;
/// Text files larger than this are not diffed.
const MAX_TEXT_BYTES: u64 = 4 * 1024 * 1024;
/// Source files a review compares. Build output (aux, log, bbl, pdf) is not text here.
const TEXT_EXTENSIONS: &[&str] = &[
    "tex", "ltx", "sty", "cls", "clo", "def", "cfg", "dtx", "ins", "bib", "bst", "bbx", "cbx",
    "md", "txt",
];

/// Project-relative path (forward slashes) to file text.
type TextFiles = BTreeMap<String, String>;

/// In-memory review tasks (M1 keeps no durable state). Each task owns
/// `<vault>/.agentero/review/<id>` with a `base` and a `work` copy of the
/// project. `.agentero` is outside the file tree, watcher and sync, while the
/// Vault's file scope still lets the window build and read both copies.
pub struct ReviewService {
    tasks: Mutex<HashMap<String, Task>>,
}

struct Task {
    window: String,
    /// Canonical Vault, for release matching and path checks.
    vault: PathBuf,
    /// The Vault as the window spells it; snapshot paths use this spelling.
    shown_vault: PathBuf,
    project: PathBuf,
    root: PathBuf,
    source: PathBuf,
    /// Root file relative to the project.
    root_rel: PathBuf,
    dir: PathBuf,
    base_hash: String,
    work_hash: String,
    round: u32,
    seq: u32,
    turns: u32,
    hunks: Vec<Hunk>,
}

struct Hunk {
    id: String,
    path: String,
    created: bool,
    section: Option<String>,
    old: Range<usize>,
    new: Range<usize>,
    before: String,
    after: String,
    decision: ReviewDecision,
}

impl Default for ReviewService {
    fn default() -> Self {
        Self::new()
    }
}

impl ReviewService {
    pub fn new() -> Self {
        Self {
            tasks: Mutex::new(HashMap::new()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Task>> {
        self.tasks.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// Copy the project that owns `tex` and open a review of its text files.
    pub fn start(&self, window: &str, vault: &str, tex: &str) -> Result<ReviewSnapshot, AppError> {
        let shown_vault = PathBuf::from(vault.trim_end_matches(['/', '\\']));
        let vault = crate::features::open_request::validate_open_dir(Path::new(vault))?;
        let source = inside(&vault, tex)?;
        if !source.is_file()
            || source
                .extension()
                .is_none_or(|extension| !extension.eq_ignore_ascii_case("tex"))
        {
            return Err(AppError::message("the review needs an existing .tex file"));
        }
        let root = crate::features::compile::root::resolve_root(&source, Some(&vault)).root_path;
        let root = inside(&vault, &root)?;
        let project = crate::features::writing::project_directory_for_main(&vault, &root)
            .or_else(|| root.parent())
            .map(Path::to_path_buf)
            .ok_or_else(|| AppError::message("the project folder is unknown"))?;
        if project == vault || !project.starts_with(&vault) || !source.starts_with(&project) {
            return Err(AppError::message(
                "the review needs a project folder inside the Vault",
            ));
        }
        let root_rel = root
            .strip_prefix(&project)
            .map_err(|_| AppError::message("the root file is not part of its project"))?
            .to_path_buf();

        // Use the same skill set in both snapshots, even if the review
        // starts before the writing panel finishes its background sync.
        use agentero_core::features::managed_skills;
        managed_skills::sync_project(&project, &managed_skills::user_root())?;
        use agentero_core::features::managed_mcp;
        if let Err(error) =
            managed_mcp::sync_project(&project, managed_mcp::configured_loopback().as_deref())
        {
            log::warn!("managed MCP writing review sync: {error}");
        }
        let reviews = vault.join(".agentero").join("review");
        self.remove_stale(&reviews);
        let id = Uuid::new_v4().to_string();
        let dir = reviews.join(&id);
        let copied = copy_project(&project, &dir.join("base"))
            .and_then(|()| copy_project(&project, &dir.join("work")))
            .and_then(|()| text_files(&dir.join("base")));
        let base = match copied {
            Ok(base) => base,
            Err(error) => {
                let _ = std::fs::remove_dir_all(&dir);
                return Err(error);
            }
        };
        let base_hash = fingerprint(&base);
        let task = Task {
            window: window.into(),
            vault,
            shown_vault,
            project,
            root,
            source,
            root_rel,
            dir,
            work_hash: base_hash.clone(),
            base_hash,
            round: 1,
            seq: 1,
            turns: 0,
            hunks: Vec::new(),
        };
        let snapshot = task.snapshot(&id);
        self.lock().insert(id, task);
        Ok(snapshot)
    }

    /// Folders left by tasks this process no longer holds (a restart or a crash).
    fn remove_stale(&self, reviews: &Path) {
        let live: HashSet<String> = self.lock().keys().cloned().collect();
        let Ok(entries) = std::fs::read_dir(reviews) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !live.contains(&name) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }

    /// Current state, re-reading the work copy the Agent may have edited.
    pub fn get(&self, window: &str, id: &str) -> Result<ReviewSnapshot, AppError> {
        let mut tasks = self.lock();
        let task = owned(&mut tasks, window, id)?;
        task.refresh()?;
        Ok(task.snapshot(id))
    }

    pub fn decide(
        &self,
        app: &AppHandle,
        window: &str,
        id: &str,
        round: u32,
        hunk_id: &str,
        decision: ReviewDecision,
    ) -> Result<ReviewSnapshot, AppError> {
        let snapshot = {
            let mut tasks = self.lock();
            let task = owned(&mut tasks, window, id)?;
            task.refresh()?;
            if task.round != round {
                return Err(AppError::message("the review has a newer round"));
            }
            let hunk = task
                .hunks
                .iter_mut()
                .find(|hunk| hunk.id == hunk_id)
                .ok_or_else(|| AppError::message("hunk not found"))?;
            if hunk.decision != decision {
                hunk.decision = decision;
                task.seq += 1;
            }
            task.snapshot(id)
        };
        publish(app, window, &snapshot);
        Ok(snapshot)
    }

    /// Write the accepted hunks of `round` into the Vault. Every touched file
    /// must still hold its base text (a created file must not exist yet);
    /// all files are checked before any is written.
    pub fn apply(
        &self,
        app: &AppHandle,
        window: &str,
        id: &str,
        round: u32,
        base_revision: &str,
    ) -> Result<ReviewSnapshot, AppError> {
        let snapshot = {
            let mut tasks = self.lock();
            let task = owned(&mut tasks, window, id)?;
            task.refresh()?;
            if task.round != round || task.base_hash != base_revision {
                return Err(AppError::message("the review has a newer round"));
            }
            let mut accepted: BTreeMap<&str, Vec<&Hunk>> = BTreeMap::new();
            for hunk in &task.hunks {
                if hunk.decision == ReviewDecision::Accepted {
                    accepted.entry(hunk.path.as_str()).or_default().push(hunk);
                }
            }
            if accepted.is_empty() {
                return Err(AppError::message("no hunk is accepted"));
            }
            let base = text_files(&task.dir.join("base"))?;
            let mut writes = Vec::with_capacity(accepted.len());
            for (path, hunks) in accepted {
                let target = task.project.join(path);
                let base_text = base.get(path).map(String::as_str).unwrap_or("");
                if hunks[0].created {
                    if target.exists() {
                        return Err(AppError::message(format!(
                            "{path} already exists in the Vault; start a new review"
                        )));
                    }
                } else if std::fs::read(&target).ok().as_deref() != Some(base_text.as_bytes()) {
                    return Err(AppError::message(format!(
                        "{path} changed outside the review; start a new review"
                    )));
                }
                writes.push((path.to_string(), target, compose(base_text, &hunks)));
            }
            for (path, target, text) in &writes {
                for file in [target, &task.dir.join("base").join(path)] {
                    if let Some(parent) = file.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    crate::core::fs::atomic_write(file, text.as_bytes())?;
                }
            }
            // The base copy now follows the Vault; what the work copy still
            // differs in becomes the next round.
            let work = text_files(&task.dir.join("work"))?;
            task.rediff(work)?;
            task.snapshot(id)
        };
        publish(app, window, &snapshot);
        Ok(snapshot)
    }

    /// An Agent turn in the work copy ended: re-read the copy and tell the window.
    pub fn finish_turn(&self, app: &AppHandle, window: &str, id: &str) {
        let snapshot = {
            let mut tasks = self.lock();
            let Ok(task) = owned(&mut tasks, window, id) else {
                return;
            };
            if let Err(error) = task.refresh() {
                log::warn!(target: "agentero::writing", "review refresh after turn failed: {error}");
            }
            task.turns += 1;
            task.seq += 1;
            task.snapshot(id)
        };
        publish(app, window, &snapshot);
    }

    pub fn cancel(&self, window: &str, id: &str) -> Result<(), AppError> {
        let mut tasks = self.lock();
        owned(&mut tasks, window, id)?;
        if let Some(task) = tasks.remove(id) {
            let _ = std::fs::remove_dir_all(&task.dir);
        }
        Ok(())
    }

    /// Work copy of a task owned by `window`, for an Agent turn.
    pub fn work_dir(&self, window: &str, id: &str) -> Result<PathBuf, AppError> {
        let mut tasks = self.lock();
        let task = owned(&mut tasks, window, id)?;
        Ok(task.dir.join("work"))
    }

    pub fn release_window(&self, vault: &Path, window: &str) {
        // Same normalization as `start`.
        let vault = crate::features::open_request::validate_open_dir(vault)
            .unwrap_or_else(|_| vault.to_path_buf());
        self.release(|task| task.vault == vault && task.window == window);
    }

    pub fn release_closed_window(&self, window: &str) {
        self.release(|task| task.window == window);
    }

    fn release(&self, matches: impl Fn(&Task) -> bool) {
        self.lock().retain(|_, task| {
            if !matches(task) {
                return true;
            }
            let _ = std::fs::remove_dir_all(&task.dir);
            false
        });
    }
}

impl Task {
    /// Recompute hunks when the work copy changed; a change starts a new round.
    fn refresh(&mut self) -> Result<(), AppError> {
        let work = text_files(&self.dir.join("work"))?;
        if fingerprint(&work) == self.work_hash {
            return Ok(());
        }
        self.rediff(work)
    }

    fn rediff(&mut self, work: TextFiles) -> Result<(), AppError> {
        let base = text_files(&self.dir.join("base"))?;
        self.round += 1;
        self.seq += 1;
        self.base_hash = fingerprint(&base);
        self.work_hash = fingerprint(&work);
        self.hunks = diff_projects(&base, &work, self.round);
        Ok(())
    }

    /// A Vault path in the spelling the window used.
    fn shown(&self, path: &Path) -> String {
        path.strip_prefix(&self.vault)
            .map(|rel| self.shown_vault.join(rel))
            .unwrap_or_else(|_| path.to_path_buf())
            .to_string_lossy()
            .into_owned()
    }

    fn snapshot(&self, id: &str) -> ReviewSnapshot {
        ReviewSnapshot {
            task_id: id.into(),
            seq: self.seq,
            round: self.round,
            turns: self.turns,
            project_dir: self.shown(&self.project),
            root_path: self.shown(&self.root),
            source_path: self.shown(&self.source),
            base_root: self.shown(&self.dir.join("base").join(&self.root_rel)),
            work_root: self.shown(&self.dir.join("work").join(&self.root_rel)),
            work_dir: self.shown(&self.dir.join("work")),
            base_revision: self.base_hash.clone(),
            hunks: self
                .hunks
                .iter()
                .map(|hunk| ReviewHunk {
                    id: hunk.id.clone(),
                    path: hunk.path.clone(),
                    created: hunk.created,
                    section: hunk.section.clone(),
                    before_start: hunk.old.start as u32 + 1,
                    before: hunk.before.clone(),
                    after_start: hunk.new.start as u32 + 1,
                    after: hunk.after.clone(),
                    decision: hunk.decision,
                })
                .collect(),
        }
    }
}

/// Base text with the given hunks of one file replaced by their work text.
fn compose(base: &str, hunks: &[&Hunk]) -> String {
    let lines: Vec<&str> = base.split_inclusive('\n').collect();
    let mut sorted = hunks.to_vec();
    sorted.sort_by_key(|hunk| hunk.old.start);
    let mut out = String::with_capacity(base.len());
    let mut cursor = 0;
    for hunk in sorted {
        out.push_str(&lines[cursor..hunk.old.start].concat());
        out.push_str(&hunk.after);
        cursor = hunk.old.end;
    }
    out.push_str(&lines[cursor..].concat());
    out
}

/// Hunks of every text file the work copy changed or added. A file the work
/// copy deleted is not reviewed in M1.
fn diff_projects(base: &TextFiles, work: &TextFiles, round: u32) -> Vec<Hunk> {
    let mut out = Vec::new();
    for (path, after) in work {
        let before = base.get(path);
        if before == Some(after) {
            continue;
        }
        let created = before.is_none();
        let before = before.map(String::as_str).unwrap_or("");
        let diff = similar::TextDiff::from_lines(before, after.as_str());
        let old = diff.old_slices();
        let new = diff.new_slices();
        for group in diff.grouped_ops(0) {
            let (Some(first), Some(last)) = (group.first(), group.last()) else {
                continue;
            };
            let old_range = first.old_range().start..last.old_range().end;
            let new_range = first.new_range().start..last.new_range().end;
            out.push(Hunk {
                id: format!("{round}-{}", out.len() + 1),
                path: path.clone(),
                created,
                section: section_before(&new[..new_range.start.min(new.len())]),
                before: old[old_range.clone()].concat(),
                after: new[new_range.clone()].concat(),
                old: old_range,
                new: new_range,
                decision: ReviewDecision::Pending,
            });
        }
    }
    out
}

const SECTIONING: &[&str] = &[
    r"\subsubsection",
    r"\subsection",
    r"\section",
    r"\chapter",
    r"\part",
];

/// Title of the last sectioning command in `lines`, read from its braces.
fn section_before(lines: &[&str]) -> Option<String> {
    lines.iter().rev().find_map(|line| {
        let code = line.split('%').next().unwrap_or("");
        SECTIONING.iter().find_map(|command| {
            let at = code.rfind(command)?;
            let mut rest = code[at + command.len()..].trim_start();
            rest = rest.strip_prefix('*').unwrap_or(rest).trim_start();
            if rest.starts_with('[') {
                rest = &rest[rest.find(']')? + 1..];
            }
            let body = rest.trim_start().strip_prefix('{')?;
            let mut depth = 1usize;
            let end = body.char_indices().find_map(|(index, ch)| {
                match ch {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                (depth == 0).then_some(index)
            });
            let title = end.map_or(body, |end| &body[..end]).trim();
            (!title.is_empty()).then(|| title.to_string())
        })
    })
}

/// UTF-8 source files under `dir`, keyed by forward-slash relative path.
fn text_files(dir: &Path) -> Result<TextFiles, AppError> {
    let mut files = TextFiles::new();
    let walker = walkdir::WalkDir::new(dir)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| entry.file_name() != ".git");
    for entry in walker {
        let entry = entry.map_err(|error| AppError::message(error.to_string()))?;
        if !entry.file_type().is_file()
            || entry.metadata().map(|meta| meta.len()).unwrap_or(u64::MAX) > MAX_TEXT_BYTES
        {
            continue;
        }
        let is_text = entry.path().extension().is_some_and(|extension| {
            TEXT_EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        });
        if !is_text {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        let rel = entry
            .path()
            .strip_prefix(dir)
            .map_err(|error| AppError::message(error.to_string()))?;
        files.insert(rel.to_string_lossy().replace('\\', "/"), text);
    }
    Ok(files)
}

fn fingerprint(files: &TextFiles) -> String {
    let mut hasher = Sha256::new();
    for (path, text) in files {
        hasher.update(path.as_bytes());
        hasher.update([0]);
        hasher.update(Sha256::digest(text.as_bytes()));
    }
    hex::encode(hasher.finalize())
}

fn owned<'a>(
    tasks: &'a mut HashMap<String, Task>,
    window: &str,
    id: &str,
) -> Result<&'a mut Task, AppError> {
    tasks
        .get_mut(id)
        .filter(|task| task.window == window)
        .ok_or_else(|| AppError::message("review task not found"))
}

/// Absolute path of `raw` when it lies inside the Vault.
fn inside(vault: &Path, raw: &str) -> Result<PathBuf, AppError> {
    crate::core::fs::vault_relative(vault, raw)
        .filter(|rel| !rel.is_empty())
        .map(|rel| vault.join(rel))
        .ok_or_else(|| AppError::message("the path is outside the Vault"))
}

/// Copy regular files and folders; symlinks and `.git` stay behind so the copy
/// shares nothing writable with the Vault.
fn copy_project(from: &Path, to: &Path) -> Result<(), AppError> {
    let (mut files, mut bytes) = (0usize, 0u64);
    let walker = walkdir::WalkDir::new(from)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| entry.file_name() != ".git");
    for entry in walker {
        let entry = entry.map_err(|error| AppError::message(error.to_string()))?;
        let rel = entry
            .path()
            .strip_prefix(from)
            .map_err(|error| AppError::message(error.to_string()))?;
        let target = to.join(rel);
        let kind = entry.file_type();
        if kind.is_dir() {
            std::fs::create_dir_all(&target)?;
        } else if kind.is_file() {
            files += 1;
            bytes += entry.metadata().map(|meta| meta.len()).unwrap_or(0);
            if files > MAX_FILES || bytes > MAX_BYTES {
                return Err(AppError::message("the project is too large to review"));
            }
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn publish(app: &AppHandle, window: &str, snapshot: &ReviewSnapshot) {
    let _ = app.emit_to(
        tauri::EventTarget::webview_window(window),
        "writing:review-changed",
        snapshot,
    );
}
