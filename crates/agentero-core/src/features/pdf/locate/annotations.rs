//! `papers/<id>/marks/annotations.json` — the EmbedPDF annotation transfer blob
//! that the viewer treats as the single source of truth for highlights/批注.
//!
//! The desktop writer is `src/lib/pdf/highlight/annotation-store.ts`; this side
//! must stay byte-compatible with it (2-space pretty JSON + trailing newline,
//! deduped by `annotation.id`).

use crate::error::AppError;
use crate::features::pdf_locate::{LocateMatch, NormRect};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

/// `PdfAnnotationSubtype.HIGHLIGHT` from `@embedpdf/models`.
const HIGHLIGHT_SUBTYPE: u8 = 9;
/// `PdfAnnotationSubtype.UNDERLINE` from `@embedpdf/models`.
const UNDERLINE_SUBTYPE: u8 = 10;
/// `HIGHLIGHT_OPACITY` from `src/lib/pdf/highlight/palette.ts`.
const HIGHLIGHT_OPACITY: f32 = 0.4;
/// Underlines are a stroke, not a translucent fill. Matches `migrate-marks.ts`.
const UNDERLINE_OPACITY: f32 = 1.0;

/// `HIGHLIGHT_HEX` from `src/lib/pdf/highlight/palette.ts`. Drifting from that
/// table makes CLI highlights render in a color the picker cannot round-trip.
pub fn highlight_hex(color: &str) -> Option<&'static str> {
    match color {
        "yellow" => Some("#fcd34d"),
        "green" => Some("#86efac"),
        "blue" => Some("#7dd3fc"),
        "pink" => Some("#f9a8d4"),
        "purple" => Some("#d8b4fe"),
        _ => None,
    }
}

pub fn annotations_path(paper_dir: &Path) -> PathBuf {
    paper_dir.join("marks").join("annotations.json")
}

/// Read the transfer items, tolerating a missing or malformed file (the viewer
/// does the same — see `loadAnnotationItems`).
pub fn load(paper_dir: &Path) -> Vec<Value> {
    let path = annotations_path(paper_dir);
    let Ok(text) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Array(items)) => items,
        _ => Vec::new(),
    }
}

/// Extract the selected text across current and legacy mark record formats.
pub fn quote(mark: &Value) -> Option<&str> {
    mark["quote"]
        .as_str()
        .or_else(|| mark["anchor"]["quote"].as_str())
        .or_else(|| mark["annotation"]["custom"]["quote"].as_str())
        .or_else(|| {
            mark["elements"]
                .as_array()?
                .iter()
                .find_map(|element| element["quote"].as_str())
        })
}

/// One transfer item to append, plus older ids the same annotation may already
/// be stored under (for Zotero: `zotero-{itemID}` written before stable
/// fallback ids). An alias is only trusted when the stored item under it is
/// the same mark (same `pageIndex` and quote): itemIDs are reused across data
/// directories, so an alias alone can name an unrelated annotation.
#[derive(Debug, Clone)]
pub struct AppendItem {
    pub item: Value,
    pub aliases: Vec<String>,
}

impl From<Value> for AppendItem {
    fn from(item: Value) -> Self {
        Self {
            item,
            aliases: Vec::new(),
        }
    }
}

/// What [`append_items`] did with each incoming and stored item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AppendReport {
    pub added: usize,
    /// Incoming items whose id, or an alias naming the same mark, is already
    /// stored (or repeated in the batch).
    pub already_present: usize,
    /// Incoming items added although an alias was stored, because the stored
    /// item under it is a different mark (other page or quote).
    pub alias_mismatches: usize,
    /// Incoming items without `annotation.id`; never written.
    pub dropped_without_id: usize,
    /// Repeated ids that were already in the file, collapsed to their first copy.
    pub collapsed_duplicates: usize,
}

/// Append `items`, dropping ids that already exist, then write atomically so a
/// concurrently reading viewer never sees a half-written array. Returns the
/// number added; items without an id are logged.
pub fn append(paper_dir: &Path, items: Vec<Value>) -> Result<usize, AppError> {
    let report = append_items(paper_dir, items.into_iter().map(AppendItem::from).collect())?;
    if report.dropped_without_id > 0 {
        log::warn!(
            "annotations: dropped {} item(s) without annotation.id in {}",
            report.dropped_without_id,
            paper_dir.display()
        );
    }
    if report.collapsed_duplicates > 0 {
        log::info!(
            "annotations: collapsed {} repeated stored id(s) in {}",
            report.collapsed_duplicates,
            paper_dir.display()
        );
    }
    Ok(report.added)
}

/// [`append`] with aliases and a per-reason count.
///
/// Repeated ids already in the file are collapsed to their first copy (the
/// viewer keeps the first too), and the file is rewritten for that even when
/// nothing new is added. Stored items without an id are left as they are.
pub fn append_items(paper_dir: &Path, items: Vec<AppendItem>) -> Result<AppendReport, AppError> {
    let mut report = AppendReport::default();
    if items.is_empty() {
        return Ok(report);
    }
    let mut seen: HashSet<String> = HashSet::new();
    // What each kept id holds, to check an alias hit is really the same mark.
    let mut marks: HashMap<String, MarkFingerprint> = HashMap::new();
    let mut kept = Vec::new();
    for item in load(paper_dir) {
        if let Some(id) = annotation_id(&item) {
            if !seen.insert(id.clone()) {
                report.collapsed_duplicates += 1;
                continue;
            }
            marks.insert(id, mark_fingerprint(&item));
        }
        kept.push(item);
    }
    for AppendItem { item, aliases } in items {
        let Some(id) = annotation_id(&item) else {
            report.dropped_without_id += 1;
            continue;
        };
        if seen.contains(&id) {
            report.already_present += 1;
            continue;
        }
        let fingerprint = mark_fingerprint(&item);
        // An empty quote (a note without selected text, or a future ink /
        // image mark) cannot tell two marks on one page apart, so an alias
        // is not trusted for it and the item is imported.
        let trust_alias = fingerprint.1.as_deref() != Some("");
        let mut alias_stored = false;
        let mut same_mark = false;
        for alias in &aliases {
            if let Some(stored) = marks.get(alias) {
                alias_stored = true;
                same_mark |= trust_alias && *stored == fingerprint;
            }
        }
        if same_mark {
            report.already_present += 1;
            continue;
        }
        if alias_stored {
            report.alias_mismatches += 1;
        }
        seen.insert(id.clone());
        marks.insert(id, fingerprint);
        kept.push(item);
        report.added += 1;
    }
    if report.added > 0 || report.collapsed_duplicates > 0 {
        write_all(paper_dir, &kept)?;
    }
    Ok(report)
}

/// Patch one annotation in place. Returns false when the id is unknown.
pub fn update(
    paper_dir: &Path,
    id: &str,
    contents: Option<&str>,
    color: Option<&str>,
) -> Result<bool, AppError> {
    let mut items = load(paper_dir);
    let Some(item) = items
        .iter_mut()
        .find(|i| annotation_id(i).as_deref() == Some(id))
    else {
        return Ok(false);
    };
    let Some(anno) = item.get_mut("annotation").and_then(Value::as_object_mut) else {
        return Ok(false);
    };
    if let Some(text) = contents {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            anno.remove("contents");
        } else {
            anno.insert("contents".into(), json!(trimmed));
        }
    }
    if let Some(color) = color {
        let hex = highlight_hex(color)
            .ok_or_else(|| AppError::message(format!("unknown highlight color '{color}'")))?;
        anno.insert("strokeColor".into(), json!(hex));
        let custom = anno
            .entry("custom")
            .or_insert_with(|| json!({}))
            .as_object_mut();
        if let Some(custom) = custom {
            custom.insert("paletteKey".into(), json!(color));
        }
    }
    anno.insert("modified".into(), json!(now_iso()));
    write_all(paper_dir, &items)?;
    Ok(true)
}

pub fn remove(paper_dir: &Path, id: &str) -> Result<bool, AppError> {
    let items = load(paper_dir);
    let before = items.len();
    let kept: Vec<Value> = items
        .into_iter()
        .filter(|i| annotation_id(i).as_deref() != Some(id))
        .collect();
    if kept.len() == before {
        return Ok(false);
    }
    write_all(paper_dir, &kept)?;
    Ok(true)
}

/// Page and whitespace-collapsed quote of a transfer item; `None` where absent.
type MarkFingerprint = (Option<u64>, Option<String>);

fn mark_fingerprint(item: &Value) -> MarkFingerprint {
    let anno = item.get("annotation");
    let page = anno
        .and_then(|a| a.get("pageIndex"))
        .and_then(Value::as_u64);
    let quote = anno
        .and_then(|a| a.get("custom"))
        .and_then(|c| c.get("quote"))
        .and_then(Value::as_str)
        .map(|q| q.split_whitespace().collect::<Vec<_>>().join(" "));
    (page, quote)
}

fn annotation_id(item: &Value) -> Option<String> {
    item.get("annotation")?
        .get("id")?
        .as_str()
        .map(str::to_string)
}

fn write_all(paper_dir: &Path, items: &[Value]) -> Result<(), AppError> {
    let path = annotations_path(paper_dir);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| AppError::message(format!("create marks/: {e}")))?;
    }
    let body = format!(
        "{}\n",
        serde_json::to_string_pretty(items)
            .map_err(|e| AppError::message(format!("serialize annotations: {e}")))?
    );
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, body).map_err(|e| AppError::message(format!("write annotations: {e}")))?;
    fs::rename(&tmp, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        AppError::message(format!("replace annotations.json: {e}"))
    })?;
    Ok(())
}

/// Build a HIGHLIGHT transfer item from a locate hit. Geometry goes back to
/// page points, which is what the viewer's `segmentRects` carry.
pub fn highlight_item(
    id: &str,
    hit: &LocateMatch,
    quote: &str,
    color: &str,
    comment: Option<&str>,
    created_iso: &str,
) -> Result<Value, AppError> {
    let hex = highlight_hex(color)
        .ok_or_else(|| AppError::message(format!("unknown highlight color '{color}'")))?;
    let rects = if hit.rects.is_empty() {
        vec![NormRect {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        }]
    } else {
        hit.rects.clone()
    };
    Ok(text_markup_item(
        id,
        hit.page.saturating_sub(1),
        &rects,
        hit.page_width,
        hit.page_height,
        false,
        quote,
        hex,
        color,
        comment,
        created_iso,
    ))
}

/// Highlight or underline in the viewer's transfer format.
///
/// `stroke_hex` is what gets painted. `palette_key` is one of the desktop
/// swatch names so the color picker can round-trip a Zotero color that is
/// only near a swatch.
#[allow(clippy::too_many_arguments)]
pub fn text_markup_item(
    id: &str,
    page_index: u32,
    rects: &[NormRect],
    page_width: f32,
    page_height: f32,
    underline: bool,
    quote: &str,
    stroke_hex: &str,
    palette_key: &str,
    comment: Option<&str>,
    created_iso: &str,
) -> Value {
    let bounds = union_rect(rects).unwrap_or(NormRect {
        x: 0.0,
        y: 0.0,
        w: 1.0,
        h: 1.0,
    });
    let segments: Vec<Value> = rects
        .iter()
        .map(|r| point_rect(r, page_width, page_height))
        .collect();
    let mut anno = json!({
        "type": if underline { UNDERLINE_SUBTYPE } else { HIGHLIGHT_SUBTYPE },
        "id": id,
        "pageIndex": page_index,
        "rect": point_rect(&bounds, page_width, page_height),
        "segmentRects": segments,
        "strokeColor": stroke_hex,
        "opacity": if underline { UNDERLINE_OPACITY } else { HIGHLIGHT_OPACITY },
        "created": created_iso,
        "custom": { "app": "agentero", "paletteKey": palette_key, "quote": quote },
    });
    if let Some(text) = comment.map(str::trim).filter(|s| !s.is_empty()) {
        anno["contents"] = json!(text);
    }
    json!({ "annotation": anno })
}

fn point_rect(r: &NormRect, page_width: f32, page_height: f32) -> Value {
    json!({
        "origin": { "x": r.x * page_width, "y": r.y * page_height },
        "size": { "width": r.w * page_width, "height": r.h * page_height },
    })
}

fn union_rect(rects: &[NormRect]) -> Option<NormRect> {
    let first = rects.first()?;
    let mut min_x = first.x;
    let mut min_y = first.y;
    let mut max_x = first.x + first.w;
    let mut max_y = first.y + first.h;
    for r in rects.iter().skip(1) {
        min_x = min_x.min(r.x);
        min_y = min_y.min(r.y);
        max_x = max_x.max(r.x + r.w);
        max_y = max_y.max(r.y + r.h);
    }
    Some(NormRect {
        x: min_x,
        y: min_y,
        w: max_x - min_x,
        h: max_y - min_y,
    })
}

/// RFC3339 UTC with milliseconds — the shape `JSON.stringify(new Date())` emits,
/// which is what the viewer reads back out of `created`.
pub fn now_iso() -> String {
    chrono::Utc::now()
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}

/// Annotation id, matching the desktop's `crypto.randomUUID()` highlights.
pub fn new_annotation_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Short url-safe id for a per-id mark file (`marks/<id>.json`).
///
/// Must come from real randomness: a clock-seeded generator repeats its k-th
/// output across runs, and two marks sharing an id inside one paper break
/// `mark get` / `mark delete` and make `[[@id]]` links ambiguous.
pub fn new_mark_id() -> String {
    const ALPHABET: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ_abcdefghijklmnopqrstuvwxyz-";
    uuid::Uuid::new_v4()
        .as_bytes()
        .iter()
        .take(10)
        .map(|b| ALPHABET[(*b % 64) as usize] as char)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit() -> LocateMatch {
        LocateMatch {
            page: 3,
            char_index: 10,
            char_count: 5,
            rects: vec![
                NormRect {
                    x: 0.1,
                    y: 0.2,
                    w: 0.3,
                    h: 0.02,
                },
                NormRect {
                    x: 0.1,
                    y: 0.24,
                    w: 0.2,
                    h: 0.02,
                },
            ],
            page_width: 600.0,
            page_height: 800.0,
        }
    }

    #[test]
    fn builds_highlight_in_page_points() {
        let item = highlight_item(
            "abc",
            &hit(),
            "quote",
            "yellow",
            Some("note"),
            "2026-01-01T00:00:00.000Z",
        )
        .expect("item");
        let anno = &item["annotation"];
        assert_eq!(anno["type"], 9);
        assert_eq!(anno["pageIndex"], 2);
        assert_eq!(anno["strokeColor"], "#fcd34d");
        assert_eq!(anno["contents"], "note");
        assert_eq!(anno["segmentRects"][0]["origin"]["x"], 60.0);
        assert_eq!(anno["segmentRects"][0]["size"]["width"], 180.0);
        // Union spans both lines: y 0.2..0.26 → 160..208 points.
        assert_eq!(anno["rect"]["origin"]["y"], 160.0);
        assert!((anno["rect"]["size"]["height"].as_f64().unwrap() - 48.0).abs() < 0.01);
    }

    #[test]
    fn omits_contents_without_comment() {
        let item = highlight_item(
            "abc",
            &hit(),
            "q",
            "green",
            None,
            "2026-01-01T00:00:00.000Z",
        )
        .expect("item");
        assert!(item["annotation"].get("contents").is_none());
    }

    #[test]
    fn rejects_unknown_color() {
        assert!(highlight_item("a", &hit(), "q", "chartreuse", None, "x").is_err());
    }

    #[test]
    fn append_dedupes_by_id() {
        let dir = tempfile::tempdir().expect("tmp");
        let paper = dir.path();
        let item = highlight_item("dup", &hit(), "q", "yellow", None, "x").expect("item");
        assert_eq!(append(paper, vec![item.clone()]).expect("first"), 1);
        assert_eq!(append(paper, vec![item]).expect("second"), 0);
        assert_eq!(load(paper).len(), 1);
        let raw = fs::read_to_string(annotations_path(paper)).expect("read");
        assert!(
            raw.ends_with("]\n"),
            "trailing newline like the desktop writer"
        );
    }

    #[test]
    fn update_and_remove_round_trip() {
        let dir = tempfile::tempdir().expect("tmp");
        let paper = dir.path();
        let item = highlight_item("id1", &hit(), "q", "yellow", None, "x").expect("item");
        append(paper, vec![item]).expect("append");
        assert!(update(paper, "id1", Some("hello"), Some("blue")).expect("update"));
        let items = load(paper);
        assert_eq!(items[0]["annotation"]["contents"], "hello");
        assert_eq!(items[0]["annotation"]["strokeColor"], "#7dd3fc");
        assert_eq!(items[0]["annotation"]["custom"]["paletteKey"], "blue");
        assert!(!update(paper, "missing", Some("x"), None).expect("miss"));
        assert!(remove(paper, "id1").expect("remove"));
        assert!(load(paper).is_empty());
    }

    fn item_with_id(id: &str) -> Value {
        highlight_item(id, &hit(), "q", "yellow", None, "x").expect("item")
    }

    #[test]
    fn append_counts_items_without_an_id() {
        let dir = tempfile::tempdir().expect("tmp");
        let paper = dir.path();
        let no_id = json!({ "annotation": { "type": 9 } });
        let report = append_items(
            paper,
            vec![item_with_id("a").into(), no_id.clone().into(), no_id.into()],
        )
        .expect("append");
        assert_eq!(
            report,
            AppendReport {
                added: 1,
                dropped_without_id: 2,
                ..Default::default()
            }
        );
        assert_eq!(load(paper).len(), 1);
    }

    #[test]
    fn append_skips_an_item_whose_alias_is_stored() {
        let dir = tempfile::tempdir().expect("tmp");
        let paper = dir.path();
        append(paper, vec![item_with_id("zotero-13")]).expect("old import");
        let again = AppendItem {
            item: item_with_id("zotero-ATT1-0123456789abcdef"),
            aliases: vec!["zotero-13".into()],
        };
        let report = append_items(paper, vec![again]).expect("append");
        assert_eq!(report.added, 0);
        assert_eq!(report.already_present, 1);
        let items = load(paper);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["annotation"]["id"], "zotero-13");
    }

    fn quoted_item(id: &str, page: u32, quote: &str) -> Value {
        json!({ "annotation": { "id": id, "pageIndex": page, "custom": { "quote": quote } } })
    }

    #[test]
    fn append_trusts_an_alias_only_for_the_same_mark() {
        let dir = tempfile::tempdir().expect("tmp");
        let paper = dir.path();
        append(paper, vec![quoted_item("zotero-13", 2, "Old  highlight")]).expect("old import");
        let incoming = |id: &str, page: u32, quote: &str| AppendItem {
            item: quoted_item(id, page, quote),
            aliases: vec!["zotero-13".into()],
        };
        // Same page and quote (whitespace aside): the old import of this mark.
        let report =
            append_items(paper, vec![incoming("zotero-KEY1", 2, "Old highlight")]).expect("same");
        assert_eq!((report.added, report.already_present), (0, 1));
        // Another library reused itemID 13 for a different annotation.
        let report = append_items(
            paper,
            vec![
                incoming("zotero-KEY2", 2, "Other text"),
                incoming("zotero-KEY3", 5, "Old highlight"),
            ],
        )
        .expect("different");
        assert_eq!(report.added, 2);
        assert_eq!(report.alias_mismatches, 2);
        assert_eq!(report.already_present, 0);
        assert_eq!(load(paper).len(), 3);
    }

    #[test]
    fn append_does_not_trust_an_alias_for_an_empty_quote() {
        let dir = tempfile::tempdir().expect("tmp");
        let paper = dir.path();
        // A note without selected text, stored under the old itemID id.
        append(paper, vec![quoted_item("zotero-13", 2, "")]).expect("old import");
        // Another library reused itemID 13 for its own empty-quote note on the
        // same page: nothing shows it is the same mark, so it is imported.
        let report = append_items(
            paper,
            vec![AppendItem {
                item: quoted_item("zotero-KEY4", 2, "  "),
                aliases: vec!["zotero-13".into()],
            }],
        )
        .expect("append");
        assert_eq!(report.added, 1);
        assert_eq!(report.already_present, 0);
        assert_eq!(report.alias_mismatches, 1);
        assert_eq!(load(paper).len(), 2);
    }

    #[test]
    fn append_collapses_ids_already_repeated_in_the_file() {
        let dir = tempfile::tempdir().expect("tmp");
        let paper = dir.path();
        let mut first = item_with_id("dup");
        first["annotation"]["contents"] = json!("first");
        write_all(paper, &[first, item_with_id("dup"), item_with_id("other")]).expect("seed");
        let report = append_items(paper, vec![item_with_id("other").into()]).expect("append");
        assert_eq!(report.added, 0);
        assert_eq!(report.already_present, 1);
        assert_eq!(report.collapsed_duplicates, 1);
        let items = load(paper);
        assert_eq!(items.len(), 2);
        // The first copy wins, like the viewer.
        assert_eq!(items[0]["annotation"]["contents"], "first");
        assert_eq!(items[1]["annotation"]["id"], "other");
    }

    #[test]
    fn append_dedupes_repeats_within_one_batch() {
        let dir = tempfile::tempdir().expect("tmp");
        let paper = dir.path();
        let report = append_items(
            paper,
            vec![item_with_id("x").into(), item_with_id("x").into()],
        )
        .expect("append");
        assert_eq!(report.added, 1);
        assert_eq!(report.already_present, 1);
        assert_eq!(load(paper).len(), 1);
    }
}
