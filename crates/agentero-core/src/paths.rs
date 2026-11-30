//! Application data directories following the [XDG Base Directory
//! Specification](https://specifications.freedesktop.org/basedir-spec/latest/).
//!
//! | Kind | Env | Default (Unix) | Contents |
//! |------|-----|----------------|----------|
//! | config | `$XDG_CONFIG_HOME` | `~/.config` | `agentero/settings.json`, `agents.json`, `plugins.json` |
//! | cache | `$XDG_CACHE_HOME` | `~/.cache` | remote work mirrors, PDF blobs, Wiki index cache |
//! | data | `$XDG_DATA_HOME` | `~/.local/share` | `usage.sqlite` (device-local activity), `feeds.sqlite` |
//! | state | `$XDG_STATE_HOME` | `~/.local/state` | reserved |
//!
//! On Windows and iOS, when XDG env vars are unset, falls back to the platform
//! dirs crate (Windows: `config` → `%APPDATA%`, `cache` → `%LOCALAPPDATA%`;
//! iOS: `Library/Application Support` / `Library/Caches` — the container root
//! itself is not writable, so `~/.config` would fail with EPERM).
//!
//! Android never reads XDG env vars or the `dirs` crate: `dirs` returns `None`
//! there, and the old `"."` fallback resolved against the read-only process
//! cwd (`./agentero/wiki: Read-only file system`). The Host initializes the
//! Tauri app-private roots at startup; until then (or if that fails) paths
//! resolve under `/data/user/0/<package>`, never relative to the cwd.

use std::path::{Path, PathBuf};

#[cfg(target_os = "android")]
static ANDROID_PATHS: std::sync::OnceLock<AndroidPaths> = std::sync::OnceLock::new();

#[cfg(target_os = "android")]
struct AndroidPaths {
    config: PathBuf,
    data: PathBuf,
    cache: PathBuf,
}

#[cfg(target_os = "android")]
#[derive(Clone, Copy)]
enum AndroidDir {
    Config,
    Data,
    Cache,
}

/// Set the app-private roots before Android loads settings or opens a Vault.
#[cfg(target_os = "android")]
pub fn init_android_paths(config: PathBuf, data: PathBuf, cache: PathBuf) -> std::io::Result<()> {
    let temp = cache.join("agentero").join("tmp");
    std::fs::create_dir_all(&temp)?;
    // The OS fallback is normally /data/local/tmp, which app UIDs cannot write.
    let _ = tempfile::env::override_temp_dir(&temp);
    // std::env::temp_dir() and SQLite's unix VFS (spill files for sorts,
    // temp tables, VACUUM) read TMPDIR. Without it SQLite falls back to the
    // read-only process cwd. Set once during setup, before stores open.
    std::env::set_var("TMPDIR", &temp);
    if ANDROID_PATHS
        .set(AndroidPaths {
            config,
            data,
            cache,
        })
        .is_err()
    {
        log::warn!(target: "agentero::paths", "Android paths were already initialized");
    }
    Ok(())
}

#[cfg(target_os = "android")]
fn android_dir(kind: AndroidDir) -> PathBuf {
    if let Some(paths) = ANDROID_PATHS.get() {
        return match kind {
            AndroidDir::Config => paths.config.clone(),
            AndroidDir::Data => paths.data.clone(),
            AndroidDir::Cache => paths.cache.clone(),
        };
    }
    static WARNED: std::sync::Once = std::sync::Once::new();
    WARNED.call_once(|| {
        log::warn!(
            target: "agentero::paths",
            "Android paths requested before init; using the package directory"
        );
    });
    let package = std::fs::read("/proc/self/cmdline")
        .ok()
        .and_then(|bytes| package_from_cmdline(&bytes));
    android_fallback_dir(
        package.as_deref(),
        kind_name(kind),
        &tempfile::env::temp_dir(),
    )
}

#[cfg(target_os = "android")]
fn kind_name(kind: AndroidDir) -> &'static str {
    match kind {
        AndroidDir::Config | AndroidDir::Data => "files",
        AndroidDir::Cache => "cache",
    }
}

/// Process name from `/proc/self/cmdline`, without a `:service` suffix.
#[cfg(any(test, target_os = "android"))]
fn package_from_cmdline(bytes: &[u8]) -> Option<String> {
    let first = bytes.split(|b| *b == 0).next()?;
    let name = std::str::from_utf8(first).ok()?.split(':').next()?.trim();
    let valid = !name.is_empty()
        && !name.contains('/')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_');
    valid.then(|| name.to_string())
}

/// Absolute app-private directory used before the Host initializes the roots.
#[cfg(any(test, target_os = "android"))]
fn android_fallback_dir(package: Option<&str>, kind: &str, temp_dir: &Path) -> PathBuf {
    match package {
        Some(package) => PathBuf::from("/data/user/0").join(package).join(kind),
        None => temp_dir.join("agentero-fallback").join(kind),
    }
}

/// Resolve XDG config home (`$XDG_CONFIG_HOME` or platform default).
pub fn xdg_config_home() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        android_dir(AndroidDir::Config)
    }
    #[cfg(not(target_os = "android"))]
    {
        if let Some(p) = env_dir("XDG_CONFIG_HOME") {
            return p;
        }
        #[cfg(any(windows, target_os = "ios"))]
        {
            dirs::config_dir().unwrap_or_else(|| PathBuf::from("."))
        }
        #[cfg(not(any(windows, target_os = "ios")))]
        {
            home_dir().join(".config")
        }
    }
}

/// Resolve XDG cache home (`$XDG_CACHE_HOME` or platform default).
pub fn xdg_cache_home() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        android_dir(AndroidDir::Cache)
    }
    #[cfg(not(target_os = "android"))]
    {
        if let Some(p) = env_dir("XDG_CACHE_HOME") {
            return p;
        }
        #[cfg(any(windows, target_os = "ios"))]
        {
            dirs::cache_dir().unwrap_or_else(|| PathBuf::from("."))
        }
        #[cfg(not(any(windows, target_os = "ios")))]
        {
            home_dir().join(".cache")
        }
    }
}

/// `$XDG_CONFIG_HOME/agentero` (created on demand by callers).
pub fn agentero_config_dir() -> PathBuf {
    xdg_config_home().join("agentero")
}

/// Resolve XDG data home (`$XDG_DATA_HOME` or platform default).
pub fn xdg_data_home() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        android_dir(AndroidDir::Data)
    }
    #[cfg(not(target_os = "android"))]
    {
        if let Some(p) = env_dir("XDG_DATA_HOME") {
            return p;
        }
        #[cfg(any(windows, target_os = "ios"))]
        {
            dirs::data_dir().unwrap_or_else(|| PathBuf::from("."))
        }
        #[cfg(not(any(windows, target_os = "ios")))]
        {
            home_dir().join(".local").join("share")
        }
    }
}

/// `$XDG_CACHE_HOME/agentero` (created on demand by callers).
pub fn agentero_cache_dir() -> PathBuf {
    xdg_cache_home().join("agentero")
}

/// `$XDG_DATA_HOME/agentero` (created on demand by callers).
pub fn agentero_data_dir() -> PathBuf {
    xdg_data_home().join("agentero")
}

/// Machine-local app data that must never roam with a user profile:
/// `%LOCALAPPDATA%\agentero` on Windows. Elsewhere, and whenever
/// `XDG_DATA_HOME` is set, the same as [`agentero_data_dir`].
pub fn agentero_local_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if env_dir("XDG_DATA_HOME").is_none() {
            if let Some(dir) = dirs::data_local_dir() {
                return dir.join("agentero");
            }
        }
    }
    agentero_data_dir()
}

/// Device-local activity log: `…/agentero/usage.sqlite`.
pub fn usage_db_path() -> PathBuf {
    agentero_data_dir().join("usage.sqlite")
}

/// Plaza feed subscriptions + item cache: `…/agentero/feeds.sqlite`.
pub fn feeds_db_path() -> PathBuf {
    agentero_data_dir().join("feeds.sqlite")
}

/// ONNX / other large assets: `$XDG_CACHE_HOME/agentero/models`.
pub fn agentero_models_dir() -> PathBuf {
    agentero_cache_dir().join("models")
}

/// Owned by the built-in ChatGPT tunnel supervisor:
/// `$XDG_CACHE_HOME/agentero/mcp-tunnel` (private `--profile-dir`, health url, log).
pub fn mcp_tunnel_dir() -> PathBuf {
    agentero_cache_dir().join("mcp-tunnel")
}

/// App settings file: `…/agentero/settings.json`.
pub fn settings_path() -> PathBuf {
    agentero_config_dir().join("settings.json")
}

/// Plugin manifest: `…/agentero/plugins.json`, beside [`settings_path`].
///
/// Load and store live in [`crate::plugins`]. Nothing reads this file at startup.
pub fn plugins_path() -> PathBuf {
    agentero_config_dir().join("plugins.json")
}

/// Agent registry file: `…/agentero/agents.json`.
pub fn agents_path() -> PathBuf {
    agentero_config_dir().join("agents.json")
}

/// Long-lived desktop Bridge identity and paired-device registry.
pub fn bridge_config_dir() -> PathBuf {
    agentero_config_dir().join("bridge")
}

/// Private working directory for a spawned ACP agent when no Vault is known
/// (initialize probe, warm before a Vault opens, history listing).
///
/// Never fall back to the process working directory: a macOS GUI app launched
/// by LaunchServices has `/` as its cwd, so an agent that inspects its process
/// cwd treats the whole filesystem as its workspace and enumerates `$HOME`.
/// That trips macOS TCC prompts for Music / Desktop / Downloads / iCloud Drive
/// / other apps' data (#570).
///
/// Created on demand; if the data dir is not writable, try an Agentero-only
/// subdirectory of the OS temp dir. If both locations fail, return an error
/// rather than use the process cwd or the whole temp directory.
pub fn agent_scratch_dir() -> std::io::Result<PathBuf> {
    agent_scratch_dir_in(&agentero_data_dir(), &tempfile::env::temp_dir())
}

fn agent_scratch_dir_in(data_dir: &Path, temp_dir: &Path) -> std::io::Result<PathBuf> {
    let dir = data_dir.join("agent-cwd");
    match std::fs::create_dir_all(&dir) {
        Ok(()) => Ok(dir),
        Err(primary_error) => {
            let fallback = temp_dir.join("agentero").join("agent-cwd");
            std::fs::create_dir_all(&fallback).map_err(|fallback_error| {
                std::io::Error::new(
                    fallback_error.kind(),
                    format!(
                        "cannot create agent scratch directory at {} ({primary_error}) or {} ({fallback_error})",
                        dir.display(),
                        fallback.display(),
                    ),
                )
            })?;
            Ok(fallback)
        }
    }
}

/// Pre-XDG path used by older builds (`dirs::config_dir()/agentero`).
/// On Linux this often equals the XDG path; on macOS it was
/// `~/Library/Application Support/agentero`.
pub fn legacy_config_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|p| p.join("agentero"))
}

/// If `target` is missing but a legacy file exists, copy it once (best-effort).
pub fn migrate_legacy_file(file_name: &str, target: &std::path::Path) {
    if target.exists() {
        return;
    }
    let Some(legacy_dir) = legacy_config_dir() else {
        return;
    };
    // Same directory as the new path — nothing to migrate.
    if legacy_dir == agentero_config_dir() {
        return;
    }
    let src = legacy_dir.join(file_name);
    if !src.is_file() {
        return;
    }
    if let Some(parent) = target.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match std::fs::copy(&src, target) {
        Ok(_) => {
            log::info!(
                target: "agentero::paths",
                "migrated {file_name} from {} → {}",
                src.display(),
                target.display()
            );
        }
        Err(e) => {
            log::warn!(
                target: "agentero::paths",
                "failed to migrate {file_name} from {}: {e}",
                src.display()
            );
        }
    }
}

#[cfg(not(target_os = "android"))]
fn env_dir(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Fallback home directory for XDG defaults. Only used where the `~/.config`
/// convention applies (not Windows/iOS), hence the cfg gate to avoid a
/// dead-code warning on those builds.
#[cfg(not(any(windows, target_os = "ios", target_os = "android")))]
fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_dir_ends_with_agentero() {
        let p = agentero_config_dir();
        assert_eq!(p.file_name().and_then(|s| s.to_str()), Some("agentero"));
    }

    #[test]
    fn settings_agents_and_plugins_share_config_dir() {
        let settings = settings_path();
        let agents = agents_path();
        let plugins = plugins_path();
        assert_eq!(settings.parent(), agents.parent());
        assert_eq!(settings.parent(), plugins.parent());
        assert_eq!(
            plugins.file_name().and_then(|s| s.to_str()),
            Some("plugins.json")
        );
    }

    #[test]
    fn cache_dir_ends_with_agentero() {
        let p = agentero_cache_dir();
        assert_eq!(p.file_name().and_then(|s| s.to_str()), Some("agentero"));
    }

    #[test]
    fn models_dir_under_cache() {
        let p = agentero_models_dir();
        assert_eq!(p.file_name().and_then(|s| s.to_str()), Some("models"));
        assert_eq!(p.parent(), Some(agentero_cache_dir().as_path()));
    }

    #[test]
    fn mcp_tunnel_dir_under_cache() {
        let p = mcp_tunnel_dir();
        assert_eq!(p.file_name().and_then(|s| s.to_str()), Some("mcp-tunnel"));
        assert_eq!(p.parent(), Some(agentero_cache_dir().as_path()));
    }

    #[test]
    fn data_dir_ends_with_agentero() {
        let p = agentero_data_dir();
        assert_eq!(p.file_name().and_then(|s| s.to_str()), Some("agentero"));
    }

    #[test]
    fn android_package_parses_process_name() {
        assert_eq!(
            package_from_cmdline(b"com.poco_ai.agentero\0").as_deref(),
            Some("com.poco_ai.agentero")
        );
        assert_eq!(
            package_from_cmdline(b"com.poco_ai.agentero:worker\0").as_deref(),
            Some("com.poco_ai.agentero")
        );
        assert_eq!(package_from_cmdline(b"/system/bin/app_process\0"), None);
        assert_eq!(package_from_cmdline(b"\0"), None);
    }

    #[test]
    fn android_fallback_is_always_absolute() {
        let temp = std::env::temp_dir();
        let with_package = android_fallback_dir(Some("com.poco_ai.agentero"), "cache", &temp);
        assert_eq!(
            with_package,
            PathBuf::from("/data/user/0/com.poco_ai.agentero/cache")
        );
        assert!(with_package.has_root());
        let without = android_fallback_dir(None, "files", &temp);
        assert!(without.starts_with(&temp));
        assert_ne!(without, PathBuf::from("./files"));
    }

    #[test]
    fn agent_scratch_dir_prefers_and_reuses_the_data_directory() {
        let root = tempfile::tempdir().unwrap();
        let data_dir = root.path().join("data");
        let temp_dir = root.path().join("temp");
        let expected = data_dir.join("agent-cwd");

        for _ in 0..2 {
            let cwd = agent_scratch_dir_in(&data_dir, &temp_dir).unwrap();
            assert_eq!(cwd, expected);
            assert!(cwd.is_dir());
        }
        assert!(!temp_dir.exists());
    }

    #[test]
    fn agent_scratch_fallback_stays_in_a_dedicated_subdirectory() {
        let root = tempfile::tempdir().unwrap();
        let blocked_data_dir = root.path().join("data-file");
        std::fs::write(&blocked_data_dir, b"not a directory").unwrap();
        let temp_dir = root.path().join("temp");
        std::fs::create_dir(&temp_dir).unwrap();

        let cwd = agent_scratch_dir_in(&blocked_data_dir, &temp_dir).unwrap();
        assert_eq!(cwd, temp_dir.join("agentero").join("agent-cwd"));
        assert!(cwd.is_dir());
    }

    #[test]
    fn agent_scratch_dir_errors_when_both_locations_are_unavailable() {
        let root = tempfile::tempdir().unwrap();
        let data_dir = root.path().join("data-file");
        let temp_dir = root.path().join("temp-file");
        std::fs::write(&data_dir, b"not a directory").unwrap();
        std::fs::write(&temp_dir, b"not a directory").unwrap();

        let error = agent_scratch_dir_in(&data_dir, &temp_dir).unwrap_err();
        let message = error.to_string();
        assert!(message.contains("cannot create agent scratch directory"));
        assert!(message.contains(&data_dir.join("agent-cwd").display().to_string()));
        assert!(message.contains(
            &temp_dir
                .join("agentero")
                .join("agent-cwd")
                .display()
                .to_string()
        ));
    }

    #[test]
    fn usage_db_under_data_dir() {
        let p = usage_db_path();
        assert_eq!(p.file_name().and_then(|s| s.to_str()), Some("usage.sqlite"));
        assert_eq!(p.parent(), Some(agentero_data_dir().as_path()));
    }

    #[test]
    fn feeds_db_under_data_dir() {
        let p = feeds_db_path();
        assert_eq!(p.file_name().and_then(|s| s.to_str()), Some("feeds.sqlite"));
        assert_eq!(p.parent(), Some(agentero_data_dir().as_path()));
    }
}
