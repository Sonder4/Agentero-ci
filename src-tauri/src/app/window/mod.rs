//! Desktop window helpers (new window, settings window).

#[cfg(target_os = "linux")]
mod chat_sidebar_lifecycle;
#[cfg(all(
    feature = "desktop",
    not(any(target_os = "ios", target_os = "android"))
))]
pub(crate) mod chatgpt_cli;
pub mod commands;
#[cfg(target_os = "linux")]
pub(super) mod linux;
#[cfg(windows)]
pub mod pinch_zoom;
#[cfg(target_os = "linux")]
pub(super) mod webkit_recovery;
