//! Bounded, read-only view of the app's own logs.

use super::{is_agentero_log_file, timeline};
use chrono::{DateTime, Local, NaiveDateTime, TimeZone, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const MAX_FILE_BYTES: u64 = 2_000_000;
const MAX_FILES: usize = 5;
const MAX_ROWS: usize = 200;
const MAX_ERROR_GROUPS: usize = 50;

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Filters {
    since: Option<DateTime<Utc>>,
    until: Option<DateTime<Utc>>,
    level: Option<Level>,
    keyword: Option<String>,
    operation: Option<String>,
    limit: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Level {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Row {
    pub timestamp: DateTime<Utc>,
    level: Level,
    pub source: String,
    pub operation: Option<String>,
    pub code: Option<String>,
    pub message: String,
    session: Option<String>,
    window: Option<String>,
    version: Option<String>,
    platform: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Results {
    pub entries: Vec<Row>,
    pub matched_count: usize,
    pub error_counts: BTreeMap<String, usize>,
}

static REDACTIONS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (r"(?i)\b(?:https?|socks5h?|socks4a?)://[^/\s@]+@", "[redacted-url-credentials]@"),
        (r#"(?i)\b(?:set[-_ ]?cookie|cookie|authorization|proxy[-_ ]?authorization)["']?\s*[:=][^\r\n<]*"#, "[redacted-header]"),
        (r#"(?i)[\w.-]*(?:api[-_ ]?key|access[-_ ]?key|token|secret|password|passwd|cookie|credential|signature)[\w.-]*["']?\s*[:=]\s*(?:"[^"\r\n]*"|'[^'\r\n]*'|[^\s,;}&]+)"#, "[redacted-secret]"),
        (r"(?i)\b(?:bearer|basic)\s+[a-z0-9._~+/=-]+|\b(?:sk-[a-z0-9_-]{8,}|gh[pousr]_[a-z0-9_]{8,}|github_pat_[a-z0-9_]{8,}|xox[baprs]-[a-z0-9-]+|eyJ[a-z0-9_-]+\.[a-z0-9_-]+\.[a-z0-9_-]+)", "[redacted-token]"),
        (r"(?i)[a-z0-9.!#$%&'*+/=?^_`{|}~-]+@[a-z0-9-]+(?:\.[a-z0-9-]+)+", "[redacted-email]"),
        (r#"(?i)(?:[a-z]:[\\/]+(?:Users|Documents and Settings)[\\/]+|/(?:Users|home)/)[^\\/\r\n"<>|]+|(?:^|\s)/root(?:/|\b)"#, "[home]/"),
    ]
    .into_iter()
    .map(|(pattern, replacement)| (Regex::new(pattern).expect("valid redaction pattern"), replacement))
    .collect()
});

static HOME_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let Some(directory) = dirs::home_dir().filter(|path| path.parent().is_some()) else {
        return Vec::new();
    };
    let directory = directory.to_string_lossy();
    [
        directory.to_string(),
        directory.replace('\\', "/"),
        directory.replace('/', "\\").replace('\\', "\\\\"),
    ]
    .iter()
    .filter_map(|form| Regex::new(&format!("(?i){}", regex::escape(form))).ok())
    .collect()
});

pub(super) fn redact(text: &str) -> String {
    let mut safe = text.to_owned();
    for pattern in HOME_PATTERNS.iter() {
        safe = pattern.replace_all(&safe, "[home]").into_owned();
    }
    for (pattern, replacement) in REDACTIONS.iter() {
        safe = pattern.replace_all(&safe, *replacement).into_owned();
    }
    safe
}

fn clean(value: &str, size: usize) -> String {
    agentero_core::log_util::trunc(&redact(value), size)
}

fn parse_log(line: &str) -> Option<Row> {
    let (date, rest) = line.strip_prefix('[')?.split_once("][")?;
    let (time, rest) = rest.split_once("][")?;
    let (level, rest) = rest.split_once("][")?;
    let level = match level {
        "ERROR" => Level::Error,
        "WARN" => Level::Warn,
        "INFO" => Level::Info,
        "DEBUG" => Level::Debug,
        "TRACE" => Level::Trace,
        _ => return None,
    };
    let (target, message) = rest.split_once("] ")?;
    let local =
        NaiveDateTime::parse_from_str(&format!("{date} {time}"), "%Y-%m-%d %H:%M:%S").ok()?;
    let timestamp = Local.from_local_datetime(&local).earliest()?.to_utc();
    let operation = message
        .strip_prefix("op start ")
        .or_else(|| message.strip_prefix("op end "))
        .and_then(|text| text.split_whitespace().next())
        .map(|name| clean(name, 160));
    let code = message
        .split_once(" error_code=")
        .and_then(|(_, text)| text.split_whitespace().next())
        .map(|code| clean(code, 160));
    Some(Row {
        timestamp,
        level,
        source: clean(target, 160),
        operation,
        code,
        message: clean(message, 1000),
        session: None,
        window: None,
        version: None,
        platform: None,
    })
}

fn recent_logs(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_name().to_str().is_some_and(is_agentero_log_file)
            || !entry.file_type()?.is_file()
        {
            continue;
        }
        paths.push((entry.metadata()?.modified()?, entry.path()));
    }
    paths.sort_unstable_by(|a, b| b.cmp(a));
    Ok(paths
        .into_iter()
        .take(MAX_FILES)
        .map(|(_, path)| path)
        .collect())
}

fn read_log(dir: &Path, path: &Path) -> io::Result<Vec<Row>> {
    // Only simple regular files immediately inside the canonical log directory.
    if !fs::symlink_metadata(path)?.file_type().is_file()
        || path.canonicalize()?.parent() != Some(dir)
    {
        return Ok(Vec::new());
    }
    let mut file = File::open(path)?;
    let offset = file.metadata()?.len().saturating_sub(MAX_FILE_BYTES);
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(text
        .lines()
        .skip(usize::from(offset != 0))
        .filter_map(parse_log)
        .collect())
}

pub(super) fn read_logs(dir: &Path) -> io::Result<Vec<Row>> {
    let mut rows = Vec::new();
    for path in recent_logs(dir)? {
        match read_log(dir, &path) {
            // The log may rotate or be cleared between listing and reading.
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            result => rows.extend(result?),
        }
    }
    Ok(rows)
}

pub(super) fn read_timeline(dir: &Path) -> io::Result<Vec<Row>> {
    if dir
        .join(timeline::FILE_NAME)
        .symlink_metadata()
        .is_ok_and(|meta| meta.file_type().is_symlink())
    {
        return Ok(Vec::new());
    }
    Ok(timeline::read(dir)?
        .into_iter()
        .map(|entry| Row {
            timestamp: entry.timestamp,
            level: Level::Error,
            source: clean(&entry.source, 160),
            operation: Some(clean(&entry.operation, 160)),
            code: entry.code.map(|value| clean(&value, 160)),
            message: clean(&entry.message, 1000),
            session: entry.session.map(|value| clean(&value, 160)),
            window: entry.window.map(|value| clean(&value, 160)),
            version: Some(clean(&entry.version, 160)),
            platform: Some(clean(&entry.platform, 160)),
        })
        .collect())
}

pub(super) fn query(dir: &Path, filters: &Filters) -> io::Result<Results> {
    if matches!((filters.since, filters.until), (Some(since), Some(until)) if since > until) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "since must be at or before until",
        ));
    }
    let dir = dir.canonicalize()?;
    let mut rows = read_timeline(&dir)?;
    rows.extend(read_logs(&dir)?);
    let keyword = filters.keyword.as_ref().map(|text| text.to_lowercase());
    rows.retain(|row| {
        filters.since.is_none_or(|since| row.timestamp >= since)
            && filters.until.is_none_or(|until| row.timestamp <= until)
            && filters.level.is_none_or(|level| row.level == level)
            && filters.operation.as_ref().is_none_or(|operation| {
                row.operation
                    .as_ref()
                    .is_some_and(|name| name.eq_ignore_ascii_case(operation))
            })
            && keyword
                .as_ref()
                .is_none_or(|word| row.message.to_lowercase().contains(word))
    });
    let mut error_counts = BTreeMap::new();
    for row in rows.iter().filter(|row| row.level == Level::Error) {
        let key = row.operation.as_deref().unwrap_or(&row.source);
        let group = match row.code.as_deref() {
            Some(code) if code != key => format!("{key} ({code})"),
            _ => key.to_owned(),
        };
        *error_counts.entry(group).or_insert(0) += 1;
    }
    let mut groups: Vec<_> = error_counts.into_iter().collect();
    groups.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let error_counts = groups.into_iter().take(MAX_ERROR_GROUPS).collect();
    let matched_count = rows.len();
    rows.sort_by_key(|row| std::cmp::Reverse(row.timestamp));
    rows.truncate(filters.limit.unwrap_or(50).clamp(1, MAX_ROWS));
    Ok(Results {
        entries: rows,
        matched_count,
        error_counts,
    })
}
