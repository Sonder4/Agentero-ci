//! Bounded error timeline fed by the existing Host and Webview logger.

use agentero_core::fs::{atomic_write_with, AtomicOpts};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub(super) const FILE_NAME: &str = "agentero-errors.json";
const MAX_RECORDS: usize = 256;
const MAX_BYTES: usize = 512 * 1024;
static LOG_DIR: OnceLock<PathBuf> = OnceLock::new();
static WRITE: Mutex<()> = Mutex::new(());

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Entry {
    pub timestamp: chrono::DateTime<chrono::Utc>,
    pub source: String,
    pub operation: String,
    pub code: Option<String>,
    pub message: String,
    pub session: Option<String>,
    pub window: Option<String>,
    pub version: String,
    pub platform: String,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Detail {
    pub operation: String,
    pub code: Option<String>,
    pub message: String,
    pub session: Option<String>,
    pub window: Option<String>,
}

impl Detail {
    fn into_entry(self, source: &str) -> Entry {
        let short = |value: String| agentero_core::log_util::trunc(&value, 160);
        Entry {
            timestamp: chrono::Utc::now(),
            source: source.to_owned(),
            operation: short(self.operation),
            code: self.code.map(short),
            message: agentero_core::log_util::trunc(&self.message, 1000),
            session: self.session.map(short),
            window: self.window.map(short),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            platform: std::env::consts::OS.to_owned(),
        }
    }
}

pub(super) fn directory() -> Option<&'static Path> {
    LOG_DIR.get().map(PathBuf::as_path)
}

pub(super) fn init(dir: PathBuf) {
    if LOG_DIR.set(dir).is_err() {
        return;
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        // A panic can happen inside logging. Never wait for the writer here.
        if let (Some(dir), Ok(_guard)) = (LOG_DIR.get(), WRITE.try_lock()) {
            let message = panic
                .payload()
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| panic.payload().downcast_ref::<String>().map(String::as_str))
                .unwrap_or("Rust panic");
            let entry = Detail {
                operation: "panic".into(),
                code: None,
                message: panic.location().map_or_else(
                    || message.to_owned(),
                    |location| format!("{location}: {message}"),
                ),
                session: None,
                window: None,
            };
            let _ = append(dir, entry.into_entry("panic"));
        }
        previous(panic);
    }));
}

pub(super) fn capture(record: &log::Record<'_>) {
    let Some(dir) = LOG_DIR.get() else { return };
    let line = record.args().to_string();
    // tauri-plugin-log supplies `[date][time][level][target] message`.
    let message = if line.starts_with('[') {
        line.split_once("][ERROR][")
            .and_then(|(_, tail)| tail.split_once("] "))
            .map_or(line.as_str(), |(_, message)| message)
    } else {
        &line
    };
    let (source, detail) = match record.target() {
        "agentero::op" => ("host", operation_error(message)),
        "agentero::diagnostic::agent" => ("agent", serde_json::from_str(message).ok()),
        target if target.starts_with("webview") => (
            "frontend",
            message
                .strip_prefix("DIAGNOSTIC_ERROR ")
                .and_then(|json| serde_json::from_str(json).ok()),
        ),
        _ => return,
    };
    if let Some(detail) = detail {
        let _guard = WRITE.lock().unwrap_or_else(|error| error.into_inner());
        if let Err(error) = append(dir, detail.into_entry(source)) {
            // Avoid recursion through the logger.
            eprintln!("Failed to write the Agentero error timeline: {error}");
        }
    }
}

fn operation_error(message: &str) -> Option<Detail> {
    let (operation, fields) = message.strip_prefix("op end ")?.split_once(" ok=false ")?;
    let (fields, error) = fields.split_once(" error_code=")?;
    let (code, message) = error.split_once(" error=")?;
    let field = |names: &[&str]| {
        fields.split_whitespace().find_map(|part| {
            let (key, value) = part.split_once('=')?;
            (names.contains(&key) && !value.is_empty()).then(|| value.to_owned())
        })
    };
    Some(Detail {
        operation: operation.to_owned(),
        code: Some(code.to_owned()),
        message: message.to_owned(),
        session: field(&["session", "session_id", "sessionId"]),
        window: field(&["window", "window_label", "windowLabel"]),
    })
}

pub(super) fn read(dir: &Path) -> io::Result<Vec<Entry>> {
    let path = dir.join(FILE_NAME);
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    if !meta.file_type().is_file() || meta.len() > MAX_BYTES as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid error timeline file",
        ));
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "error timeline exceeds size limit",
        ));
    }
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}

fn append(dir: &Path, entry: Entry) -> io::Result<()> {
    let mut entries = match read(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::InvalidData => Vec::new(),
        Err(error) => return Err(error),
    };
    entries.push(entry);
    let mut retained = &entries[entries.len().saturating_sub(MAX_RECORDS)..];
    loop {
        let raw = serde_json::to_vec(retained).map_err(io::Error::other)?;
        if raw.len() <= MAX_BYTES {
            return atomic_write_with(&dir.join(FILE_NAME), &raw, &AtomicOpts::OWNER_ONLY);
        }
        retained = &retained[(retained.len() / 4).max(1)..];
    }
}

pub(super) fn clear(dir: &Path) -> io::Result<bool> {
    let _guard = WRITE.lock().unwrap_or_else(|error| error.into_inner());
    match fs::remove_file(dir.join(FILE_NAME)) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}
