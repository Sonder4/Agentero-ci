//! Official agy releases and process-start identity; no bundled/pinned runtime.
use super::discovery::resolve_command;
use crate::features::agent::models::{AgentDescriptor, AgentTemplate};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

#[derive(Default)]
struct ProcessState {
    updating: bool,
    turns: usize,
    processes: usize,
}
fn process_state() -> &'static Mutex<ProcessState> {
    static STATE: OnceLock<Mutex<ProcessState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(ProcessState::default()))
}
pub(crate) struct ProcessLease {
    turn: bool,
}
impl Drop for ProcessLease {
    fn drop(&mut self) {
        let mut state = process_state()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if self.turn {
            state.turns -= 1;
        } else {
            state.processes -= 1;
        }
    }
}
pub(crate) fn lease(
    desc: &AgentDescriptor,
    local: bool,
    turn: bool,
) -> Result<Option<ProcessLease>, String> {
    if !local || desc.template != AgentTemplate::AntigravityAcp {
        return Ok(None);
    }
    let mut state = process_state()
        .lock()
        .map_err(|_| "Antigravity process lock failed")?;
    if state.updating {
        return Err("Antigravity is updating; try again after the update finishes".into());
    }
    if turn {
        state.turns += 1;
    } else {
        state.processes += 1;
    }
    Ok(Some(ProcessLease { turn }))
}
pub(crate) struct UpdateLease;
impl Drop for UpdateLease {
    fn drop(&mut self) {
        process_state()
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .updating = false;
    }
}
pub(crate) fn begin_update() -> Result<UpdateLease, String> {
    let mut state = process_state()
        .lock()
        .map_err(|_| "Antigravity process lock failed")?;
    if state.updating || state.turns > 0 {
        return Err(
            "Antigravity has a running turn; stop it before updating or uninstalling".into(),
        );
    }
    state.updating = true;
    Ok(UpdateLease)
}
pub(crate) fn wait_for_idle() -> Result<(), String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        if process_state()
            .lock()
            .map_err(|_| "Antigravity process lock failed")?
            .processes
            == 0
        {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            return Err("Antigravity processes are still stopping; retry the update".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

pub(crate) const MANIFEST_BASE: &str =
    "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests";

pub(crate) fn manifest_platform(os: &str, arch: &str, musl: bool) -> Option<String> {
    let os = match os {
        "windows" => "windows",
        "macos" => "darwin",
        "linux" => "linux",
        _ => return None,
    };
    let arch = match arch {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        _ => return None,
    };
    Some(format!(
        "{os}_{arch}{}",
        if os == "linux" && musl { "_musl" } else { "" }
    ))
}

pub(crate) fn latest_version(proxy_enabled: bool, proxy_url: &str) -> Option<String> {
    let platform = manifest_platform(
        std::env::consts::OS,
        std::env::consts::ARCH,
        cfg!(target_env = "musl"),
    )?;
    let key = format!("antigravity:{platform}");
    if let Some(version) = super::version_check::cached_npm_version(&key) {
        return Some(version);
    }
    let mut client = reqwest::blocking::Client::builder()
        .https_only(true)
        .timeout(std::time::Duration::from_secs(15));
    if proxy_enabled && !proxy_url.trim().is_empty() {
        client = client.proxy(reqwest::Proxy::all(proxy_url).ok()?);
    } else {
        client = client.no_proxy();
    }
    let response = client
        .build()
        .ok()?
        .get(format!("{MANIFEST_BASE}/{platform}.json"))
        .send();
    let version = match response
        .and_then(reqwest::blocking::Response::error_for_status)
        .and_then(|r| r.json::<serde_json::Value>())
    {
        Ok(manifest) => manifest["version"]
            .as_str()
            .and_then(|v| semver::Version::parse(v).ok())
            .map(|v| v.to_string()),
        Err(error) => {
            log::warn!("agent_version_check template=antigravity-acp outcome=failed status={:?} timeout={}", error.status().map(|s|s.as_u16()),error.is_timeout());
            None
        }
    }?;
    super::version_check::store_npm_version(&key, version.clone());
    Some(version)
}

pub(crate) fn default_binary() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("agy/bin/agy.exe"))
    }
    #[cfg(not(windows))]
    {
        Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/bin/agy"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    path: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
}
fn stamp(path: &Path) -> Option<Stamp> {
    let metadata = std::fs::metadata(path).ok()?;
    Some(Stamp {
        path: path.to_path_buf(),
        size: metadata.len(),
        modified: metadata.modified().ok(),
        created: metadata.created().ok(),
    })
}
#[derive(Clone)]
struct Observed {
    stamp: Stamp,
    version: Option<String>,
}
fn observed() -> &'static Mutex<HashMap<String, Observed>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Observed>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// In-memory probe invalidation; only a changed binary runs --version here.
pub(crate) fn refresh_descriptor(desc: &mut AgentDescriptor) {
    if desc.template != AgentTemplate::AntigravityAcp {
        return;
    }
    let Some(path) = resolve_command(&desc.command) else {
        return;
    };
    let Some(next) = stamp(&path) else { return };
    let Ok(mut cache) = observed().lock() else {
        return;
    };
    let old = cache.get(&desc.id);
    if old.is_some_and(|entry| entry.stamp == next) {
        return;
    }
    let version = old.and_then(|_| super::version_check::read_version_at(&path));
    if let Some(old) = old {
        if old.version != version {
            log::info!(
                "agent_version_changed template=antigravity-acp from={} to={}",
                old.version.as_deref().unwrap_or("unknown"),
                version.as_deref().unwrap_or("unknown")
            );
        }
        desc.last_probe_ok = None;
        desc.last_probe_agent_name = None;
        desc.last_probe_error = None;
        desc.last_probed_at = None;
    }
    cache.insert(
        desc.id.clone(),
        Observed {
            stamp: next,
            version,
        },
    );
}

pub(crate) fn record_probe(desc: &AgentDescriptor) {
    if desc.template != AgentTemplate::AntigravityAcp {
        return;
    }
    let Some(path) = resolve_command(&desc.command) else {
        return;
    };
    let Some(stamp) = stamp(&path) else { return };
    let version = super::version_check::read_version_at(&path);
    if let Ok(mut cache) = observed().lock() {
        cache.insert(desc.id.clone(), Observed { stamp, version });
    }
}

pub(crate) fn startup_variant(agent_id: &str) -> Option<String> {
    let cache = observed().lock().ok()?;
    let entry = cache.get(agent_id)?;
    let current = stamp(&entry.stamp.path)?;
    Some(format!("agy:{current:?}"))
}
