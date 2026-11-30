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
