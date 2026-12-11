// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::ffi::OsString;
use std::process::ExitCode;

fn terminal_exit(mut args: impl Iterator<Item = OsString>) -> Option<ExitCode> {
    match args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
        Some("--help" | "-h") => {
            println!("Agentero desktop app. Usage: agentero [VAULT_PATH]");
            println!("For command-line help, run agentero-cli --help.");
            Some(ExitCode::SUCCESS)
        }
        Some("--version" | "-V") => {
            println!("Agentero {}", env!("CARGO_PKG_VERSION"));
            Some(ExitCode::SUCCESS)
        }
        // A bare relative path named 'ui' is still a valid Vault argument.
        Some("ui") if args.next().is_some() => {
            eprintln!("Run agentero-cli ui for desktop automation commands.");
            Some(ExitCode::from(2))
        }
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn raise_webkit_file_limit() -> std::io::Result<()> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let soft_limit = limit.rlim_max.min(8192);
    if soft_limit > limit.rlim_cur {
        limit.rlim_cur = soft_limit;
        if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn configure_webkit_buffer_transport() {
    if !std::path::Path::new("/sys/module/nvidia").is_dir()
        || !std::fs::read_to_string("/etc/os-release").is_ok_and(|release| {
            release
                .lines()
                .filter_map(|line| line.strip_prefix("ID="))
                .any(|id| id.trim_matches('"') == "ubuntu")
        })
    {
        return;
    }

    let version = unsafe {
        (
            webkit2gtk::ffi::webkit_get_major_version(),
            webkit2gtk::ffi::webkit_get_minor_version(),
        )
    };
    if version != (2, 50) {
        return;
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_some()
        && std::env::var_os("WEBKIT_SKIA_ENABLE_CPU_RENDERING").is_none()
    {
        std::env::set_var("WEBKIT_SKIA_ENABLE_CPU_RENDERING", "1");
    }

    const TRANSPORT_OVERRIDES: [&str; 3] = [
        "WEBKIT_FORCE_DMABUF_RENDERER",
        "WEBKIT_DMABUF_RENDERER_FORCE_SHM",
        "WEBKIT_DISABLE_DMABUF_RENDERER",
    ];
    if TRANSPORT_OVERRIDES
        .iter()
        .any(|name| std::env::var_os(name).is_some())
    {
        return;
    }

    std::env::set_var("WEBKIT_DMABUF_RENDERER_FORCE_SHM", "1");
    std::env::set_var("WEBKIT_FORCE_DMABUF_RENDERER", "1");
    const MESA_EGL_VENDOR: &str = "/usr/share/glvnd/egl_vendor.d/50_mesa.json";
    if std::env::var_os("WAYLAND_DISPLAY").is_some()
        && std::env::var_os("__EGL_VENDOR_LIBRARY_FILENAMES").is_none()
        && std::env::var_os("LIBGL_ALWAYS_SOFTWARE").is_none()
        && std::path::Path::new(MESA_EGL_VENDOR).is_file()
    {
        std::env::set_var("__EGL_VENDOR_LIBRARY_FILENAMES", MESA_EGL_VENDOR);
        std::env::set_var("LIBGL_ALWAYS_SOFTWARE", "1");
    }
}

fn main() -> ExitCode {
    if let Some(status) = terminal_exit(std::env::args_os().skip(1)) {
        return status;
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    if agentero_plugin_host::is_plugin_worker_arg(std::env::args().nth(1).as_deref()) {
        std::process::exit(agentero_plugin_host::worker_main());
    }
    if let Some(status) =
        agentero_lib::features::paper::import::pdf_parse::try_run_pdf_parse_worker()
    {
        std::process::exit(status);
    }
    if let Some(status) = agentero_lib::integration::context_mcp::try_run_context_mcp() {
        std::process::exit(status);
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    if let Some(status) = agentero_lib::integration::delegate_mcp::try_run_delegate_mcp() {
        std::process::exit(status);
    }
    if let Some(status) = agentero_lib::integration::team_mcp::try_run_team_mcp() {
        std::process::exit(status);
    }
    if let Some(status) = agentero_lib::try_run_diagnostics_query() {
        std::process::exit(status);
    }
    #[cfg(target_os = "linux")]
    {
        if let Err(error) = raise_webkit_file_limit() {
            eprintln!("Could not raise WebKit file descriptor limit: {error}");
        }
        configure_webkit_buffer_transport();
    }
    agentero_lib::run();
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_arguments_exit_before_desktop_startup() {
        for flag in ["--help", "-h", "--version", "-V"] {
            assert_eq!(
                terminal_exit([flag].into_iter().map(OsString::from)),
                Some(ExitCode::SUCCESS)
            );
        }
        assert_eq!(
            terminal_exit(["ui", "actions", "--json"].into_iter().map(OsString::from)),
            Some(ExitCode::from(2))
        );
        assert_eq!(
            terminal_exit(
                ["ui", "screenshot", "--help"]
                    .into_iter()
                    .map(OsString::from)
            ),
            Some(ExitCode::from(2))
        );
        for path in ["ui", "papers", "agentero://open?path=test"] {
            assert_eq!(terminal_exit([path].into_iter().map(OsString::from)), None);
        }
    }
}
