use super::models::{ReviewDecision, ReviewHunk, ReviewSnapshot};
use crate::core::error::AppError;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

/// A review copies the whole project twice; refuse projects this large.
const MAX_FILES: usize = 5_000;
const MAX_BYTES: u64 = 512 * 1024 * 1024;

/// In-memory review tasks (M1 keeps no durable state). Each task owns a folder
/// under the app data directory with a `base` and a `work` copy of the project.
pub struct ReviewService {
    tasks: Mutex<HashMap<String, Task>>,
}

struct Task {
    window: String,
    vault: PathBuf,
    root: PathBuf,
    target: PathBuf,
    /// Target path relative to the project directory.
    target_rel: PathBuf,
    dir: PathBuf,
    base_text: String,
    base_hash: String,
    work_hash: String,
    round: u32,
    seq: u32,
    hunks: Vec<Hunk>,
}

struct Hunk {
    id: String,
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
        // Tasks do not survive a restart, so their folders are leftovers.
        let _ = std::fs::remove_dir_all(review_root());
        Self {
            tasks: Mutex::new(HashMap::new()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Task>> {
        self.tasks.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// Copy the project that owns `tex` and open a review of that one file.
    pub fn start(&self, window: &str, vault: &str, tex: &str) -> Result<ReviewSnapshot, AppError> {
        let vault = crate::features::open_request::validate_open_dir(Path::new(vault))?;
        let target = inside(&vault, tex)?;
        if !target.is_file()
            || target
                .extension()
                .is_none_or(|extension| !extension.eq_ignore_ascii_case("tex"))
        {
            return Err(AppError::message("the review needs an existing .tex file"));
        }
        let root = crate::features::compile::root::resolve_root(&target, Some(&vault)).root_path;
        let root = inside(&vault, &root)?;
        let project = crate::features::writing::project_directory_for_main(&vault, &root)
            .or_else(|| root.parent())
            .map(Path::to_path_buf)
            .ok_or_else(|| AppError::message("the project folder is unknown"))?;
        if project == vault || !project.starts_with(&vault) {
            return Err(AppError::message(
                "the review needs a project folder inside the Vault",
            ));
        }
        let target_rel = target
            .strip_prefix(&project)
            .map_err(|_| AppError::message("the file is not part of its project"))?
            .to_path_buf();
        let base_text = std::fs::read_to_string(&target)
            .map_err(|_| AppError::message("the review needs a UTF-8 TeX file"))?;

        let id = Uuid::new_v4().to_string();
        let dir = review_root().join(&id);
        let copied = copy_project(&project, &dir.join("base"))
            .and_then(|()| copy_project(&project, &dir.join("work")));
        if let Err(error) = copied {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(error);
        }
        let base_hash = hash(base_text.as_bytes());
        let task = Task {
            window: window.into(),
            vault,
            root,
            target,
            target_rel,
            dir,
            work_hash: base_hash.clone(),
            base_hash,
            base_text,
            round: 1,
            seq: 1,
            hunks: Vec::new(),
        };
        let snapshot = task.snapshot(&id);
        self.lock().insert(id, task);
        Ok(snapshot)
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

    /// Write the accepted hunks of `round` into the Vault file, if it still
    /// holds the text the hunks were computed against.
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
            if !task
                .hunks
                .iter()
                .any(|hunk| hunk.decision == ReviewDecision::Accepted)
            {
                return Err(AppError::message("no hunk is accepted"));
            }
            let current = std::fs::read(&task.target)?;
            if hash(&current) != task.base_hash {
                return Err(AppError::message(
                    "the file changed outside the review; start a new review",
                ));
            }
            let text = task.compose();
            crate::core::fs::atomic_write(&task.target, text.as_bytes())?;
            // The base copy follows the Vault so later rounds and builds compare
            // against what was applied.
            crate::core::fs::atomic_write(
                &task.dir.join("base").join(&task.target_rel),
                text.as_bytes(),
            )?;
            task.base_hash = hash(text.as_bytes());
            task.base_text = text;
            // The applied hunks now match the work copy; what is left is a new round.
            let work = std::fs::read_to_string(task.dir.join("work").join(&task.target_rel))?;
            task.round += 1;
            task.hunks = hunks(&task.base_text, &work, task.round);
            task.seq += 1;
            task.snapshot(id)
        };
        publish(app, window, &snapshot);
        Ok(snapshot)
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
        // Same normalization as `start`; the release key keeps `\\?\` on Windows.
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
        let work = std::fs::read(self.dir.join("work").join(&self.target_rel))
            .map_err(|_| AppError::message("the reviewed file is missing from the work copy"))?;
        let work_hash = hash(&work);
        if work_hash == self.work_hash {
            return Ok(());
        }
        let work = String::from_utf8(work)
            .map_err(|_| AppError::message("the work copy is not UTF-8 text"))?;
        self.round += 1;
        self.work_hash = work_hash;
        self.hunks = hunks(&self.base_text, &work, self.round);
        self.seq += 1;
        Ok(())
    }

    fn compose(&self) -> String {
        let lines: Vec<&str> = self.base_text.split_inclusive('\n').collect();
        let mut accepted: Vec<&Hunk> = self
            .hunks
            .iter()
            .filter(|hunk| hunk.decision == ReviewDecision::Accepted)
            .collect();
        accepted.sort_by_key(|hunk| hunk.old.start);
        let mut out = String::with_capacity(self.base_text.len());
        let mut cursor = 0;
        for hunk in accepted {
            out.push_str(&lines[cursor..hunk.old.start].concat());
            out.push_str(&hunk.after);
            cursor = hunk.old.end;
        }
        out.push_str(&lines[cursor..].concat());
        out
    }

    fn snapshot(&self, id: &str) -> ReviewSnapshot {
        ReviewSnapshot {
            task_id: id.into(),
            seq: self.seq,
            round: self.round,
            root_path: self.root.to_string_lossy().into_owned(),
            target_path: self.target.to_string_lossy().into_owned(),
            work_dir: self.dir.join("work").to_string_lossy().into_owned(),
            base_revision: self.base_hash.clone(),
            hunks: self
                .hunks
                .iter()
                .map(|hunk| ReviewHunk {
                    id: hunk.id.clone(),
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

/// Changed line ranges, without context lines.
fn hunks(base: &str, work: &str, round: u32) -> Vec<Hunk> {
    let diff = similar::TextDiff::from_lines(base, work);
    let old = diff.old_slices();
    let new = diff.new_slices();
    diff.grouped_ops(0)
        .into_iter()
        .filter_map(|group| {
            let (first, last) = (group.first()?, group.last()?);
            let old_range = first.old_range().start..last.old_range().end;
            let new_range = first.new_range().start..last.new_range().end;
            Some(Hunk {
                id: format!("{round}-{}-{}", old_range.start, old_range.end),
                before: old[old_range.clone()].concat(),
                after: new[new_range.clone()].concat(),
                old: old_range,
                new: new_range,
                decision: ReviewDecision::Pending,
            })
        })
        .collect()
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

fn hash(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn review_root() -> PathBuf {
    crate::core::paths::agentero_config_dir().join("writing-review")
}

fn publish(app: &AppHandle, window: &str, snapshot: &ReviewSnapshot) {
    let _ = app.emit_to(
        tauri::EventTarget::webview_window(window),
        "writing:review-changed",
        snapshot,
    );
}
