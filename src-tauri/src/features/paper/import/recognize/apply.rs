//! Apply a deferred PDF-recognition result to an already-committed paper.
//!
//! Local PDF imports commit instantly with filename-derived metadata and a
//! placeholder folder id; the `RecognizeMetadata` job then resolves real
//! metadata and calls into this module to land it:
//!
//! - identifier hit → rename the paper folder to the canonical id through
//!   the link-aware wiki rename transaction (`papers/<slug>` →
//!   `papers/1706.03762`), including the `{id}.pdf` file and catalog paths;
//! - canonical entry already in the library → merge the placeholder into it
//!   (PDF becomes the main/attachment file; notes, marks and files the user
//!   added move over, and a placeholder that cannot be merged whole goes to
//!   the recycle bin instead of being deleted);
//! - title-only hit / no match → catalog metadata upsert in place.
//!
//! Every failure degrades to the metadata upsert — a paper is never lost or
//! left half-renamed because recognition could not be applied.

use crate::core::error::AppError;
use crate::features::lifecycle::{emit_paper_renamed, PaperRenamedEvent};
use crate::features::paper::catalog::papers::{self, PaperRecord};
use crate::features::paper::catalog::CapsCache;
use crate::features::paper::import::recognize::pdf_recognize::{
    apply_probe_fields, canonical_base_id, PdfIdentProbe,
};
use crate::features::paper::import::AppHandle;
use crate::features::vault::rename::{run_local_rename_transaction, WikiIndex};
use crate::features::vault::trash;
use agentero_core::features::markdown::frontmatter::split_off_frontmatter;
// The annotations store lives with the desktop PDF locator (as for Zotero
// highlight import); mobile builds keep a placeholder's marks in place.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
use agentero_core::features::pdf_locate::annotations;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
use serde_json::Value;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Outcome of applying one recognition result.
#[derive(Debug)]
pub(crate) enum RecognizeApply {
    /// Folder renamed to the canonical id (`from` → `to`, vault-relative).
    Renamed { from: String, to: String },
    /// Canonical entry already existed; the placeholder was merged into it.
    Merged { into: String },
    /// Catalog metadata updated in place (no folder rename).
    MetaUpdated,
    /// Result not applied (paper gone, user edited meanwhile, unsafe rename).
    Skipped(&'static str),
}

/// Upsert recognized metadata without touching the folder; a changed title
/// also appends the new title to NOTES.md frontmatter aliases (same
/// convention as the Edit-Metadata flow).
fn meta_update_in_place(
    vault: &Path,
    record: &mut PaperRecord,
    probe: &PdfIdentProbe,
    meta_source: &str,
) -> Result<(), AppError> {
    let old_title = record.title.clone();
    let path = record.path.clone();
    apply_probe_fields(record, probe, meta_source);
    papers::upsert_paper(vault, record)?;
    if record.title != old_title {
        log::info!(
            target: "agentero::import",
            "recognize in-place syncing NOTES.md: path={path}, old_title={:?}, new_title={:?}",
            old_title,
            record.title
        );
        crate::features::markdown::wiki::sync_notes_title_and_alias(
            vault,
            &path,
            &old_title,
            &record.title,
        );
    }
    Ok(())
}

/// Shared handle bundle threaded through the apply paths.
struct ApplyCtx<'a> {
    app: Option<&'a AppHandle>,
    /// Filesystem root. Job runners pass the canonical path.
    vault: &'a Path,
    /// Vault identity for frontend events. Callers pass the same string the
    /// UI used to open the vault, which may differ from `vault` by `\\?\` or
    /// a symlink prefix.
    event_vault: &'a Path,
    cache: Option<&'a CapsCache>,
}

/// Apply one recognition probe to the paper at `path_rel`.
pub(crate) async fn apply_probe_result(
    app: Option<&AppHandle>,
    vault: &Path,
    event_vault: &Path,
    cache: Option<&CapsCache>,
    index: Arc<Mutex<WikiIndex>>,
    path_rel: &str,
    probe: &PdfIdentProbe,
) -> Result<RecognizeApply, AppError> {
    let ctx = ApplyCtx {
        app,
        vault,
        event_vault,
        cache,
    };
    let path_rel = path_rel.replace('\\', "/");
    let Some(mut record) = papers::get_by_path(vault, &path_rel)? else {
        return Ok(RecognizeApply::Skipped("paper-missing"));
    };
    // The user edited metadata (Edit-Metadata marks `manual`) before
    // recognition finished — their values win, skip entirely.
    if record.meta_source.as_deref() == Some("manual") {
        return Ok(RecognizeApply::Skipped("user-edited"));
    }

    let Some(base) = canonical_base_id(probe) else {
        // No identifiers: a `title` hit still counts as recognized metadata;
        // anything else leaves the placeholder marked unresolved.
        let source = if probe.status == "ok" || probe.status == "title" {
            "recognize"
        } else {
            "local-unresolved"
        };
        meta_update_in_place(vault, &mut record, probe, source)?;
        return Ok(RecognizeApply::MetaUpdated);
    };

    let parent = Path::new(&path_rel)
        .parent()
        .and_then(|p| p.to_str())
        .unwrap_or("papers")
        .replace('\\', "/");
    let new_rel = format!("{parent}/{base}");
    if new_rel == path_rel {
        meta_update_in_place(vault, &mut record, probe, "recognize")?;
        return Ok(RecognizeApply::MetaUpdated);
    }

    // The canonical entry may already be in the library (imported earlier by
    // identifier, or the same PDF dropped twice) → merge instead of rename.
    let existing = match papers::get_by_path(vault, &new_rel)? {
        Some(target) if target.path != path_rel => Some(target),
        _ => match papers::get_by_id(vault, &base)? {
            Some(target) if target.path != path_rel => Some(target),
            _ => None,
        },
    };
    if let Some(target) = existing {
        return merge_placeholder_into(&ctx, &mut record, target, &path_rel, probe);
    }

    // A folder exists at the target without a catalog row (orphan) — never
    // clobber it; keep the placeholder and just land the metadata.
    if vault.join(&new_rel).exists() {
        log::warn!(target: "agentero::import",
            "recognize rename target exists without catalog row: {new_rel}");
        meta_update_in_place(vault, &mut record, probe, "recognize")?;
        return Ok(RecognizeApply::MetaUpdated);
    }

    rename_to_canonical(&ctx, index, record, &path_rel, &new_rel, base, probe).await
}

/// Rename the paper dir onto the link-aware wiki transaction:
/// `{dir}/{old}.pdf` → `{dir}/{base}.pdf`, then `papers/<old>` →
/// `papers/<base>` with catalog path rewrite inside the transaction and the
/// full metadata upsert after it. Any failure rolls the pdf rename back and
/// degrades to the in-place metadata update.
async fn rename_to_canonical(
    ctx: &ApplyCtx<'_>,
    index: Arc<Mutex<WikiIndex>>,
    mut record: PaperRecord,
    from_rel: &str,
    to_rel: &str,
    base: String,
    probe: &PdfIdentProbe,
) -> Result<RecognizeApply, AppError> {
    let (app, vault, cache) = (ctx.app, ctx.vault, ctx.cache);
    let dir = vault.join(from_rel);
    let old_pdf = dir.join(format!("{}.pdf", record.id));
    let new_pdf = dir.join(format!("{base}.pdf"));
    if !old_pdf.is_file() {
        meta_update_in_place(vault, &mut record, probe, "recognize")?;
        return Ok(RecognizeApply::MetaUpdated);
    }
    if let Err(e) = std::fs::rename(&old_pdf, &new_pdf) {
        // Typically the viewer holds the file open (Windows); metadata only.
        log::warn!(target: "agentero::import", "recognize pdf rename failed: {e}");
        meta_update_in_place(vault, &mut record, probe, "recognize")?;
        return Ok(RecognizeApply::MetaUpdated);
    }

    let vault_owned = vault.to_path_buf();
    let from_owned = from_rel.to_string();
    let to_owned = to_rel.to_string();
    let result = tokio::task::spawn_blocking(move || {
        let mut guard = index.lock().map_err(|e| e.to_string())?;
        run_local_rename_transaction(
            &vault_owned,
            &mut guard,
            &from_owned,
            &to_owned,
            &[],
            || {
                papers::move_under_path(&vault_owned, &from_owned, &to_owned)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            },
        )
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| AppError::message(format!("blocking task failed: {e}")))?;

    match result {
        Ok(rename_result) => {
            record.path = to_rel.to_string();
            record.id = base.clone();
            let old_title = record.title.clone();
            apply_probe_fields(&mut record, probe, "recognize");
            if let Err(e) = papers::upsert_paper(vault, &record) {
                // Paths are already consistent; stale metadata is recoverable
                // (Edit Metadata / re-recognition) — never fail the job.
                log::warn!(target: "agentero::import",
                    "post-rename metadata upsert failed: {e}");
            }
            if record.title != old_title {
                log::info!(
                    target: "agentero::import",
                    "recognize rename syncing NOTES.md: path={to_rel}, old_title={:?}, new_title={:?}",
                    old_title,
                    record.title
                );
                crate::features::markdown::wiki::sync_notes_title_and_alias(
                    vault,
                    to_rel,
                    &old_title,
                    &record.title,
                );
            }
            if let Some(c) = cache {
                c.invalidate(vault, from_rel);
                c.invalidate(vault, to_rel);
            }
            #[cfg(feature = "desktop")]
            crate::core::usage::rename_path_best_effort(&vault.to_string_lossy(), from_rel, to_rel);
            emit_paper_renamed(
                app,
                ctx.event_vault,
                PaperRenamedEvent {
                    old_paper_id: placeholder_id_from_path(from_rel),
                    new_paper_id: base,
                    old_path: from_rel.to_string(),
                    new_path: to_rel.to_string(),
                    outcome: "renamed".into(),
                    updated_sources: rename_result.updated_sources.clone(),
                    merged_content: Vec::new(),
                    leftover: "none".into(),
                },
            );
            Ok(RecognizeApply::Renamed {
                from: from_rel.to_string(),
                to: to_rel.to_string(),
            })
        }
        Err(message) => {
            // Roll the pre-rename pdf back so `{id}.pdf` stays consistent.
            let _ = std::fs::rename(&new_pdf, &old_pdf);
            log::warn!(target: "agentero::import",
                "recognize rename transaction failed, keeping placeholder: {message}");
            meta_update_in_place(vault, &mut record, probe, "recognize")?;
            Ok(RecognizeApply::MetaUpdated)
        }
    }
}

/// Merge the placeholder into an existing canonical entry: the PDF becomes
/// the entry's main `{id}.pdf` (when it has none) or lands in `attachments/`;
/// identifiers are backfilled and the placeholder row is removed. What the
/// user added to the placeholder moves over (`carry_placeholder_content`);
/// when part of it cannot, the placeholder folder goes to the recycle bin
/// instead of being deleted.
fn merge_placeholder_into(
    ctx: &ApplyCtx<'_>,
    record: &mut PaperRecord,
    mut target: PaperRecord,
    path_rel: &str,
    probe: &PdfIdentProbe,
) -> Result<RecognizeApply, AppError> {
    let (app, vault, cache) = (ctx.app, ctx.vault, ctx.cache);
    let placeholder_dir = vault.join(path_rel);
    let pdf = placeholder_dir.join(format!("{}.pdf", record.id));
    if !pdf.is_file() {
        meta_update_in_place(vault, record, probe, "recognize")?;
        return Ok(RecognizeApply::MetaUpdated);
    }

    let target_dir = vault.join(&target.path);
    let main_pdf = target_dir.join(format!("{}.pdf", target.id));
    // Marks are drawn on this PDF, so they follow it only into the main slot.
    // When the target already has a main PDF, a marked placeholder keeps its
    // PDF and goes to the recycle bin whole, so restoring it gives back a
    // paper whose marks still match its PDF.
    let becomes_main = !main_pdf.is_file();
    let marks_dir = placeholder_dir.join("marks");
    let keep_pdf = !becomes_main && marks_dir.is_dir() && !dir_is_empty(&marks_dir);
    if !keep_pdf {
        let dest = if becomes_main {
            main_pdf
        } else {
            let attachments = target_dir.join("attachments");
            std::fs::create_dir_all(&attachments)?;
            crate::features::paper::import::paper_import::unique_attachment_path(&attachments, &pdf)
        };
        if let Err(e) = std::fs::rename(&pdf, &dest) {
            log::warn!(target: "agentero::import", "merge pdf move failed: {e}");
            meta_update_in_place(vault, record, probe, "recognize")?;
            return Ok(RecognizeApply::MetaUpdated);
        }
    }

    for (slot, incoming) in [
        (&mut target.arxiv_id, &probe.arxiv_id),
        (&mut target.doi, &probe.doi),
    ] {
        if slot.is_none() {
            if let Some(v) = incoming.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
                *slot = Some(v.to_string());
            }
        }
    }
    target.updated_at = crate::core::time::now_rfc3339_millis();
    papers::upsert_paper(vault, &target)?;

    let pdf_name = format!("{}.pdf", record.id);
    let carried = carry_placeholder_content(
        &placeholder_dir,
        &target_dir,
        path_rel,
        keep_pdf.then_some(pdf_name.as_str()),
        becomes_main,
    );
    // A folder that still holds something of the user's goes to the recycle
    // bin with its catalog row. Otherwise all that is left is the import
    // shell, the catalog sidecar or parse output the target already has.
    //
    // The catalog row goes only once the folder is gone (in the recycle bin or
    // deleted). A folder left on disk without its row would still carry its
    // `metadata.json` sidecar, so auto-ingest would treat it as managed and the
    // folder would vanish from the library.
    let folder_gone = if carried.left_behind {
        match trash::trash_paths(vault, &[path_rel.to_string()]) {
            Ok(result) if result.count > 0 => true,
            Ok(_) => {
                log::warn!(target: "agentero::import",
                    "placeholder folder not moved to the recycle bin, kept: nothing trashed ({path_rel})");
                false
            }
            Err(e) => {
                log::warn!(target: "agentero::import",
                    "placeholder folder not moved to the recycle bin, kept: {e} ({path_rel})");
                false
            }
        }
    } else {
        match std::fs::remove_dir_all(&placeholder_dir) {
            Ok(()) => true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
            Err(e) => {
                log::warn!(target: "agentero::import",
                    "placeholder folder removal failed, kept: {e} ({path_rel})");
                false
            }
        }
    };
    let leftover = merge_leftover(folder_gone, carried.left_behind);
    if folder_gone {
        papers::delete_under_path(vault, path_rel)?;
    }

    if let Some(c) = cache {
        c.invalidate(vault, path_rel);
        c.invalidate(vault, &target.path);
    }

    emit_paper_renamed(
        app,
        ctx.event_vault,
        PaperRenamedEvent {
            old_paper_id: record.id.clone(),
            new_paper_id: target.id.clone(),
            old_path: path_rel.to_string(),
            new_path: target.path.clone(),
            outcome: "merged".into(),
            updated_sources: Vec::new(),
            merged_content: carried.kinds.iter().map(|kind| kind.to_string()).collect(),
            leftover: leftover.into(),
        },
    );

    Ok(RecognizeApply::Merged { into: target.path })
}

/// `PaperRenamedEvent::leftover` for a merge: whether the placeholder folder
/// is gone, and whether it still held something of the user's when it went.
fn merge_leftover(folder_gone: bool, left_behind: bool) -> &'static str {
    match (folder_gone, left_behind) {
        (true, false) => "none",
        (true, true) => "trashed",
        (false, _) => "kept",
    }
}

/// What a merge moved from the placeholder besides its PDF.
#[derive(Debug, Default)]
struct Carried {
    /// `notes`, `marks`, `source` and/or `attachments`, in first-seen order.
    kinds: Vec<&'static str>,
    /// Something the user may have made stayed in the placeholder folder.
    left_behind: bool,
}

impl Carried {
    fn note(&mut self, kind: &'static str) {
        if !self.kinds.contains(&kind) {
            self.kinds.push(kind);
        }
    }
}

/// Heading above notes merged from a placeholder; the placeholder path follows.
const MERGED_NOTES_HEADING: &str = "## Merged from";

/// Moves what the user may have added to the placeholder into the target:
///
/// - `NOTES.md` still in its import shell (`is_note_shell`) is dropped;
///   otherwise its body is appended to the target's `NOTES.md` under a
///   `MERGED_NOTES_HEADING` naming the placeholder;
/// - `marks/` follows the PDF only when it became the target's main PDF:
///   `annotations.json` items join the target's by annotation id, other mark
///   files move over unless the target has a different file by that name;
/// - `source/`, `assets/` and `PAPER.md` (parse output) are dropped when the
///   target already has them, else moved;
/// - the catalog sidecar `metadata.json`, dotfiles and empty folders are
///   dropped;
/// - anything else, and the contents of `attachments/`, goes to the target's
///   `attachments/` under a free name.
///
/// `kept` names a file that stays (a PDF whose marks could not follow it).
/// Anything that stays sets `left_behind`; the caller then moves the whole
/// placeholder folder to the recycle bin.
fn carry_placeholder_content(
    placeholder_dir: &Path,
    target_dir: &Path,
    path_rel: &str,
    kept: Option<&str>,
    marks_follow_pdf: bool,
) -> Carried {
    let mut carried = Carried::default();
    let Ok(entries) = std::fs::read_dir(placeholder_dir) else {
        carried.left_behind = placeholder_dir.exists();
        return carried;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if kept.is_some_and(|kept| name == kept) {
            carried.left_behind = true;
            continue;
        }
        let lower = name.to_string_lossy().to_ascii_lowercase();
        let done = match (lower.as_str(), path.is_dir()) {
            (dotfile, _) if dotfile.starts_with('.') => true,
            (_, true) if dir_is_empty(&path) => true,
            ("notes.md", false) => match carry_notes(&path, target_dir, path_rel) {
                Some(appended) => {
                    if appended {
                        carried.note("notes");
                    }
                    true
                }
                None => false,
            },
            ("metadata.json", false) => true,
            ("marks", true) => {
                let moved = marks_follow_pdf && carry_marks(placeholder_dir, target_dir);
                if moved {
                    carried.note("marks");
                }
                moved
            }
            ("source" | "assets", true) | ("paper.md", false) => {
                let to = target_dir.join(&name);
                if to.exists() {
                    true
                } else {
                    let moved = carry_tree(&path, &to);
                    if moved {
                        carried.note("source");
                    }
                    moved
                }
            }
            ("attachments", true) => match std::fs::read_dir(&path) {
                Ok(files) => {
                    let mut all = true;
                    for file in files.flatten() {
                        all &= carry_attachment(&file.path(), target_dir, &mut carried);
                    }
                    all
                }
                Err(_) => false,
            },
            _ => carry_attachment(&path, target_dir, &mut carried),
        };
        carried.left_behind |= !done;
    }
    carried
}

fn dir_is_empty(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_none())
}

/// True when `notes` holds nothing the user wrote: after the frontmatter,
/// only headings and quote lines. That covers every import shell (`# title`
/// plus the abstract quote) and the seeded custom template's section
/// headings, so a note is merged as soon as it has one line of its own.
fn is_note_shell(notes: &str) -> bool {
    let (_, body) = split_off_frontmatter(notes);
    body.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .all(|line| line.starts_with('#') || line.starts_with('>'))
}

/// Appends the placeholder's notes to the target's `NOTES.md`, without the
/// placeholder's own `# title` line. `Some(false)` for an untouched shell,
/// `None` when a file could not be read or written.
fn carry_notes(notes: &Path, target_dir: &Path, path_rel: &str) -> Option<bool> {
    let text = std::fs::read_to_string(notes).ok()?;
    if is_note_shell(&text) {
        return Some(false);
    }
    let (_, body) = split_off_frontmatter(&text);
    let body = match body.split_once('\n') {
        Some((first, rest)) if first.trim_start().starts_with("# ") => rest,
        _ => body.as_str(),
    };
    let target_notes = target_dir.join("NOTES.md");
    let existing = match std::fs::read_to_string(&target_notes) {
        Ok(existing) => existing,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return None,
    };
    let mut merged = existing.trim_end().to_string();
    if !merged.is_empty() {
        merged.push_str("\n\n");
    }
    merged.push_str(&format!(
        "{MERGED_NOTES_HEADING} `{path_rel}`\n\n{}\n",
        body.trim()
    ));
    crate::core::fs::atomic_write(&target_notes, merged.as_bytes()).ok()?;
    Some(true)
}

/// Whether this build merges `annotations.json` (the store is desktop-only).
const MERGES_ANNOTATIONS: bool = cfg!(not(any(target_os = "ios", target_os = "android")));

/// Merges the placeholder's `marks/` into the target's. False when a mark
/// could not join (an id-less or conflicting annotation, a different file
/// under the same name, a failed move).
fn carry_marks(placeholder_dir: &Path, target_dir: &Path) -> bool {
    carry_marks_on(placeholder_dir, target_dir, MERGES_ANNOTATIONS)
}

/// [`carry_marks`] with the platform switch as an argument, so the mobile
/// path is testable on desktop.
fn carry_marks_on(placeholder_dir: &Path, target_dir: &Path, merges_annotations: bool) -> bool {
    let marks = placeholder_dir.join("marks");
    // Without the merge, moving the other mark files would leave
    // `annotations.json` alone in the recycled placeholder, and restoring it
    // would bring back half the marks. Keep `marks/` whole instead.
    if !merges_annotations && marks.join("annotations.json").is_file() {
        return false;
    }
    let Ok(entries) = std::fs::read_dir(&marks) else {
        return false;
    };
    let mut all = true;
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name == "annotations.json" && entry.path().is_file() {
            all &= merge_annotations(placeholder_dir, target_dir);
        } else {
            all &= carry_tree(&entry.path(), &target_dir.join("marks").join(&name));
        }
    }
    all
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn annotation_key(item: &Value) -> Option<&str> {
    item.get("annotation")?.get("id")?.as_str()
}

/// `marks/annotations.json` of `paper_dir`: `Some(None)` when there is none,
/// `None` when it cannot be read as an array.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn read_annotations(paper_dir: &Path) -> Option<Option<Vec<Value>>> {
    match std::fs::read_to_string(annotations::annotations_path(paper_dir)) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(Value::Array(items)) => Some(Some(items)),
            _ => None,
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(None),
        Err(_) => None,
    }
}

/// Adds the placeholder's EmbedPDF annotations to the target's. An item the
/// target already has unchanged is skipped. A different item under the same
/// id, an item without an id, or an unreadable file returns false, so the
/// placeholder's copy is kept.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn merge_annotations(placeholder_dir: &Path, target_dir: &Path) -> bool {
    let Some(Some(incoming)) = read_annotations(placeholder_dir) else {
        return false;
    };
    let Some(existing) = read_annotations(target_dir) else {
        return false;
    };
    let existing = existing.unwrap_or_default();
    let mut all = true;
    let mut fresh = Vec::new();
    for item in incoming {
        let Some(id) = annotation_key(&item) else {
            all = false;
            continue;
        };
        match existing
            .iter()
            .find(|known| annotation_key(known) == Some(id))
        {
            Some(known) if *known == item => {}
            Some(_) => all = false,
            None => fresh.push(item),
        }
    }
    annotations::append(target_dir, fresh).is_ok() && all
}

/// Mobile: the annotations store is desktop-only, so nothing is merged and
/// the placeholder keeps its `annotations.json` (false). The caller then moves
/// the placeholder folder to the recycle bin whole, so no mark is lost.
#[cfg(any(target_os = "ios", target_os = "android"))]
fn merge_annotations(_placeholder_dir: &Path, _target_dir: &Path) -> bool {
    log::info!(
        target: "agentero::import",
        "annotations not merged on mobile; placeholder goes to the recycle bin"
    );
    false
}

/// Moves `from` to `to` when `to` is free. An identical file already at `to`
/// counts as carried, and folders merge entry by entry. False when anything
/// stays behind.
fn carry_tree(from: &Path, to: &Path) -> bool {
    if !to.exists() {
        if let Some(parent) = to.parent() {
            if std::fs::create_dir_all(parent).is_err() {
                return false;
            }
        }
        return crate::core::fs::move_path(from, to).is_ok();
    }
    if from.is_dir() && to.is_dir() {
        let Ok(entries) = std::fs::read_dir(from) else {
            return false;
        };
        let mut all = true;
        for entry in entries.flatten() {
            all &= carry_tree(&entry.path(), &to.join(entry.file_name()));
        }
        return all;
    }
    from.is_file()
        && to.is_file()
        && matches!((std::fs::read(from), std::fs::read(to)), (Ok(a), Ok(b)) if a == b)
}

/// Moves one file or folder into the target's `attachments/` under a free name.
fn carry_attachment(from: &Path, target_dir: &Path, carried: &mut Carried) -> bool {
    let attachments = target_dir.join("attachments");
    if std::fs::create_dir_all(&attachments).is_err() {
        return false;
    }
    let to =
        crate::features::paper::import::paper_import::unique_attachment_path(&attachments, from);
    let moved = crate::core::fs::move_path(from, &to).is_ok();
    if moved {
        carried.note("attachments");
    }
    moved
}

fn placeholder_id_from_path(path_rel: &str) -> String {
    Path::new(path_rel)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    // The parent imports `Value` only on desktop; the test hooks need it on
    // every target.
    use serde_json::Value;
    use std::path::PathBuf;

    #[test]
    fn marks_stay_whole_when_annotations_are_not_merged() {
        let root = temp_vault();
        let placeholder = root.join("placeholder");
        let target = root.join("target");
        let marks = placeholder.join("marks");
        std::fs::create_dir_all(&marks).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(marks.join("annotations.json"), "[]\n").unwrap();
        std::fs::write(marks.join("h1.json"), "{}\n").unwrap();

        // Mobile: nothing moves, so marks/ goes to the recycle bin in one piece.
        assert!(!carry_marks_on(&placeholder, &target, false));
        assert!(marks.join("annotations.json").is_file());
        assert!(marks.join("h1.json").is_file());
        assert!(!target.join("marks").exists());

        // Without annotations.json the other mark files still move.
        std::fs::remove_file(marks.join("annotations.json")).unwrap();
        assert!(carry_marks_on(&placeholder, &target, false));
        assert!(target.join("marks/h1.json").is_file());
        assert!(!marks.join("h1.json").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn temp_vault() -> PathBuf {
        let vault =
            std::env::temp_dir().join(format!("agentero-recognize-apply-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&vault).expect("create vault");
        vault
    }

    fn commit_placeholder(vault: &Path, id: &str) -> PaperRecord {
        let dir = vault.join(format!("papers/{id}"));
        std::fs::create_dir_all(&dir).expect("create paper dir");
        std::fs::write(dir.join(format!("{id}.pdf")), b"%PDF-1.4 fake").expect("write pdf");
        std::fs::write(dir.join("NOTES.md"), "# Placeholder\n").expect("write notes");
        let record = PaperRecord::local_pdf(id.to_string(), "Placeholder Title".into())
            .at_path(&format!("papers/{id}"));
        papers::upsert_paper(vault, &record).expect("upsert placeholder")
    }

    fn probe(status: &str, arxiv: Option<&str>, title: Option<&str>) -> PdfIdentProbe {
        PdfIdentProbe {
            file_path: "x.pdf".into(),
            status: status.into(),
            error: None,
            doi: None,
            arxiv_id: arxiv.map(str::to_string),
            title: title.map(str::to_string),
            authors: vec!["A Author".into()],
            year: Some(2017),
            abstract_text: None,
            publication: None,
            volume: None,
            issue: None,
            pages: None,
            publisher: None,
            source: "crossref".into(),
            warning: None,
        }
    }

    #[tokio::test]
    async fn renames_placeholder_to_canonical_id() {
        let vault = temp_vault();
        commit_placeholder(&vault, "attention-paper");
        let index = Arc::new(Mutex::new(WikiIndex::default()));

        let outcome = apply_probe_result(
            None,
            &vault,
            &vault,
            None,
            index,
            "papers/attention-paper",
            &probe("ok", Some("1706.03762"), Some("Attention Is All You Need")),
        )
        .await
        .expect("apply");

        match outcome {
            RecognizeApply::Renamed { from, to } => {
                assert_eq!(from, "papers/attention-paper");
                assert_eq!(to, "papers/1706.03762");
            }
            other => panic!("expected Renamed, got {other:?}"),
        }
        assert!(!vault.join("papers/attention-paper").exists());
        assert!(vault.join("papers/1706.03762/1706.03762.pdf").is_file());
        let row = papers::get_by_path(&vault, "papers/1706.03762")
            .expect("row")
            .expect("exists");
        assert_eq!(row.id, "1706.03762");
        assert_eq!(row.title, "Attention Is All You Need");
        assert_eq!(row.meta_source.as_deref(), Some("recognize"));
        assert!(papers::get_by_path(&vault, "papers/attention-paper")
            .expect("row")
            .is_none());
        let _ = std::fs::remove_dir_all(&vault);
    }

    #[tokio::test]
    async fn merges_into_existing_canonical_entry() {
        let vault = temp_vault();
        commit_placeholder(&vault, "attention-paper");
        // Existing canonical entry without a local PDF.
        let dir = vault.join("papers/1706.03762");
        std::fs::create_dir_all(&dir).expect("canonical dir");
        std::fs::write(dir.join("NOTES.md"), "# Canonical\n").expect("notes");
        let mut meta =
            PaperRecord::local_pdf("1706.03762".into(), "Attention Is All You Need".into());
        meta.arxiv_id = Some("1706.03762".into());
        let canonical = meta.at_path("papers/1706.03762");
        papers::upsert_paper(&vault, &canonical).expect("upsert canonical");

        let index = Arc::new(Mutex::new(WikiIndex::default()));
        let outcome = apply_probe_result(
            None,
            &vault,
            &vault,
            None,
            index,
            "papers/attention-paper",
            &probe("ok", Some("1706.03762"), Some("Attention Is All You Need")),
        )
        .await
        .expect("apply");

        match outcome {
            RecognizeApply::Merged { into } => assert_eq!(into, "papers/1706.03762"),
            other => panic!("expected Merged, got {other:?}"),
        }
        assert!(!vault.join("papers/attention-paper").exists());
        assert!(vault.join("papers/1706.03762/1706.03762.pdf").is_file());
        let _ = std::fs::remove_dir_all(&vault);
    }

    fn canonical_entry(vault: &Path, with_pdf: bool) {
        let dir = vault.join("papers/1706.03762");
        std::fs::create_dir_all(&dir).expect("canonical dir");
        std::fs::write(dir.join("NOTES.md"), "# Canonical\n\nMy canonical notes.\n")
            .expect("notes");
        if with_pdf {
            std::fs::write(dir.join("1706.03762.pdf"), b"%PDF-1.4 canonical").expect("pdf");
        }
        let mut meta =
            PaperRecord::local_pdf("1706.03762".into(), "Attention Is All You Need".into());
        meta.arxiv_id = Some("1706.03762".into());
        papers::upsert_paper(vault, &meta.at_path("papers/1706.03762")).expect("upsert canonical");
    }

    /// What a user does in the minutes before recognition finishes: writes a
    /// note, highlights the PDF, drops a figure next to it.
    fn work_in_placeholder(vault: &Path) {
        let dir = vault.join("papers/attention-paper");
        std::fs::write(
            dir.join("NOTES.md"),
            "---\naliases:\n  - Placeholder Title\n---\n# Placeholder\n\nAttention replaces recurrence.\n",
        )
        .expect("notes");
        let marks = dir.join("marks");
        std::fs::create_dir_all(&marks).expect("marks");
        std::fs::write(
            marks.join("annotations.json"),
            "[\n  {\n    \"annotation\": {\n      \"id\": \"a1\"\n    }\n  }\n]\n",
        )
        .expect("annotations");
        std::fs::write(marks.join("h1.json"), "{\"kind\":\"highlight\"}").expect("mark");
        std::fs::write(dir.join("figure.png"), b"png").expect("extra file");
    }

    async fn recognize_attention(vault: &Path) -> RecognizeApply {
        apply_probe_result(
            None,
            vault,
            vault,
            None,
            Arc::new(Mutex::new(WikiIndex::default())),
            "papers/attention-paper",
            &probe("ok", Some("1706.03762"), Some("Attention Is All You Need")),
        )
        .await
        .expect("apply")
    }

    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    #[tokio::test]
    async fn a_merge_carries_the_placeholder_notes_marks_and_files() {
        let vault = temp_vault();
        commit_placeholder(&vault, "attention-paper");
        work_in_placeholder(&vault);
        canonical_entry(&vault, false);

        let outcome = recognize_attention(&vault).await;

        assert!(
            matches!(outcome, RecognizeApply::Merged { .. }),
            "{outcome:?}"
        );
        let target = vault.join("papers/1706.03762");
        assert!(target.join("1706.03762.pdf").is_file());
        let notes = std::fs::read_to_string(target.join("NOTES.md")).expect("notes");
        assert_eq!(
            notes,
            "# Canonical\n\nMy canonical notes.\n\n\
             ## Merged from `papers/attention-paper`\n\nAttention replaces recurrence.\n"
        );
        let ids: Vec<_> = annotations::load(&target)
            .iter()
            .filter_map(|item| annotation_key(item).map(str::to_string))
            .collect();
        assert_eq!(ids, vec!["a1"]);
        assert!(target.join("marks/h1.json").is_file());
        assert!(target.join("attachments/figure.png").is_file());
        assert!(!vault.join("papers/attention-paper").exists());
        assert!(trash::list_trash(&vault).expect("trash").is_empty());
        let _ = std::fs::remove_dir_all(&vault);
    }

    #[tokio::test]
    async fn a_marked_placeholder_that_cannot_merge_whole_goes_to_the_recycle_bin() {
        let vault = temp_vault();
        commit_placeholder(&vault, "attention-paper");
        work_in_placeholder(&vault);
        // The target has its own PDF: the placeholder's marks cannot follow.
        canonical_entry(&vault, true);

        let outcome = recognize_attention(&vault).await;

        assert!(
            matches!(outcome, RecognizeApply::Merged { .. }),
            "{outcome:?}"
        );
        let target = vault.join("papers/1706.03762");
        assert_eq!(
            std::fs::read(target.join("1706.03762.pdf")).expect("pdf"),
            b"%PDF-1.4 canonical"
        );
        let notes = std::fs::read_to_string(target.join("NOTES.md")).expect("notes");
        assert!(notes.contains("Attention replaces recurrence."), "{notes}");
        assert!(target.join("attachments/figure.png").is_file());
        assert!(!target.join("marks").exists());
        assert!(!vault.join("papers/attention-paper").exists());
        assert!(papers::get_by_path(&vault, "papers/attention-paper")
            .expect("row")
            .is_none());
        let trashed = trash::list_trash(&vault).expect("trash");
        assert_eq!(trashed.len(), 1);
        assert_eq!(trashed[0].rel, "papers/attention-paper");
        let stored = vault
            .join(trash::TRASH_REL)
            .join(&trashed[0].batch_id)
            .join(&trashed[0].stored);
        assert!(stored.join("attention-paper.pdf").is_file());
        assert!(stored.join("marks/annotations.json").is_file());
        assert!(stored.join("marks/h1.json").is_file());
        let _ = std::fs::remove_dir_all(&vault);
    }

    #[tokio::test]
    async fn a_placeholder_the_recycle_bin_refuses_stays_with_its_catalog_row() {
        let vault = temp_vault();
        commit_placeholder(&vault, "attention-paper");
        work_in_placeholder(&vault);
        canonical_entry(&vault, true);
        // A file where the recycle bin folder should be makes every trash fail.
        let trash_root = vault.join(trash::TRASH_REL);
        std::fs::create_dir_all(trash_root.parent().expect("trash parent")).expect("parent");
        std::fs::write(&trash_root, b"not a folder").expect("block trash");
        let hooks = Arc::new(CaptureHooks::default());
        let app = AppHandle::with_hooks(hooks.clone());

        let outcome = apply_probe_result(
            Some(&app),
            &vault,
            &vault,
            None,
            Arc::new(Mutex::new(WikiIndex::default())),
            "papers/attention-paper",
            &probe("ok", Some("1706.03762"), Some("Attention Is All You Need")),
        )
        .await
        .expect("apply");

        assert!(
            matches!(outcome, RecognizeApply::Merged { .. }),
            "{outcome:?}"
        );
        let placeholder = vault.join("papers/attention-paper");
        // What could not merge is still where the user left it, and the
        // library still lists it.
        assert!(placeholder.join("attention-paper.pdf").is_file());
        assert!(placeholder.join("marks/annotations.json").is_file());
        assert!(placeholder.join("marks/h1.json").is_file());
        assert!(papers::get_by_path(&vault, "papers/attention-paper")
            .expect("row")
            .is_some());
        // What could merge did.
        let target = vault.join("papers/1706.03762");
        let notes = std::fs::read_to_string(target.join("NOTES.md")).expect("notes");
        assert!(notes.contains("Attention replaces recurrence."), "{notes}");
        assert!(target.join("attachments/figure.png").is_file());
        assert!(trash_root.is_file(), "nothing was trashed");
        // The event tells the frontend the leftover stayed at the old path.
        let captured = hooks.captured.lock().expect("hooks");
        let (_, payload) = captured
            .iter()
            .find(|(name, _)| name == crate::features::lifecycle::PAPER_RENAMED_EVENT)
            .expect("paper:renamed emitted");
        assert_eq!(payload["outcome"], "merged");
        assert_eq!(payload["leftover"], "kept");
        assert_eq!(payload["oldPath"], "papers/attention-paper");
        assert!(payload.get("placeholderTrashed").is_none());
        drop(captured);
        let _ = std::fs::remove_dir_all(&vault);
    }

    #[derive(Default)]
    struct CaptureHooks {
        captured: Mutex<Vec<(String, Value)>>,
    }

    impl agentero_core::app_handle::HostHooks for CaptureHooks {
        fn emit(&self, event: &str, payload: Value) {
            self.captured
                .lock()
                .expect("hooks")
                .push((event.to_string(), payload));
        }
    }

    #[test]
    fn merge_leftover_names_where_the_placeholder_folder_ended_up() {
        assert_eq!(merge_leftover(true, false), "none");
        assert_eq!(merge_leftover(true, true), "trashed");
        assert_eq!(merge_leftover(false, true), "kept");
        assert_eq!(merge_leftover(false, false), "kept");
    }

    #[test]
    fn only_notes_with_a_line_of_their_own_are_merged() {
        assert!(is_note_shell(
            "---\naliases:\n  - T\n---\n# T\n\n> The abstract.\n"
        ));
        assert!(is_note_shell("---\naliases: []\n---\n"));
        assert!(is_note_shell(
            "# T\n\n> abstract\n\n## Problem\n\n\n## Method\n\n\n## Results\n"
        ));
        assert!(!is_note_shell("# T\n\nMy own note.\n"));
        assert!(!is_note_shell(
            "---\naliases: []\n---\n- [ ] read section 3\n"
        ));
    }

    #[tokio::test]
    async fn title_only_updates_metadata_in_place() {
        let vault = temp_vault();
        commit_placeholder(&vault, "attention-paper");
        let index = Arc::new(Mutex::new(WikiIndex::default()));

        let outcome = apply_probe_result(
            None,
            &vault,
            &vault,
            None,
            index,
            "papers/attention-paper",
            &probe("title", None, Some("Recognized Title")),
        )
        .await
        .expect("apply");

        assert!(matches!(outcome, RecognizeApply::MetaUpdated));
        assert!(vault
            .join("papers/attention-paper/attention-paper.pdf")
            .is_file());
        let row = papers::get_by_path(&vault, "papers/attention-paper")
            .expect("row")
            .expect("exists");
        assert_eq!(row.title, "Recognized Title");
        assert_eq!(row.meta_source.as_deref(), Some("recognize"));
        let _ = std::fs::remove_dir_all(&vault);
    }

    #[tokio::test]
    async fn skips_when_user_edited_metadata_meanwhile() {
        let vault = temp_vault();
        commit_placeholder(&vault, "attention-paper");
        let mut row = papers::get_by_path(&vault, "papers/attention-paper")
            .expect("row")
            .expect("exists");
        row.meta_source = Some("manual".into());
        papers::upsert_paper(&vault, &row).expect("mark manual");

        let index = Arc::new(Mutex::new(WikiIndex::default()));
        let outcome = apply_probe_result(
            None,
            &vault,
            &vault,
            None,
            index,
            "papers/attention-paper",
            &probe("ok", Some("1706.03762"), Some("Attention Is All You Need")),
        )
        .await
        .expect("apply");

        assert!(matches!(outcome, RecognizeApply::Skipped("user-edited")));
        assert!(vault.join("papers/attention-paper").exists());
        let _ = std::fs::remove_dir_all(&vault);
    }

    #[tokio::test]
    async fn no_match_marks_unresolved() {
        let vault = temp_vault();
        commit_placeholder(&vault, "attention-paper");
        let index = Arc::new(Mutex::new(WikiIndex::default()));

        let outcome = apply_probe_result(
            None,
            &vault,
            &vault,
            None,
            index,
            "papers/attention-paper",
            &probe("no-match", None, None),
        )
        .await
        .expect("apply");

        assert!(matches!(outcome, RecognizeApply::MetaUpdated));
        let row = papers::get_by_path(&vault, "papers/attention-paper")
            .expect("row")
            .expect("exists");
        assert_eq!(row.meta_source.as_deref(), Some("local-unresolved"));
        let _ = std::fs::remove_dir_all(&vault);
    }
}
