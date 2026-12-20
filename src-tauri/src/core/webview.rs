//! Shared desktop WebView environment settings and command caller identity.
//!
//! The main window hosts embedded child WebViews (the web chat sidebar), so a
//! window and a WebView are not interchangeable. Tauri stops treating such a
//! window as a `WebviewWindow`, even while the child is hidden: injected
//! `WebviewWindow` command arguments fail and `get_webview_window` /
//! `webview_windows` skip it. `clippy.toml` bans those APIs in this crate; use
//! [`AppWebview`] for command callers and `get_window` / `get_webview` for
//! lookups. See `docs/backend/api.md`.

use std::ops::Deref;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use tauri::{
    ipc::{CommandArg, CommandItem, InvokeError},
    webview::WebviewBuilder,
    Manager, Runtime, Url, Webview, WebviewWindowBuilder,
};

/// Command argument for the calling WebView, accepted only when it is its
/// window's own content (WebView label equals window label).
///
/// An embedded child WebView is rejected, so it can never act as its host
/// window. [`Self::label`](Webview::label) is therefore both the caller's
/// WebView label and its window label.
pub struct AppWebview<R: Runtime = tauri::Wry>(Webview<R>);

impl<R: Runtime> Deref for AppWebview<R> {
    type Target = Webview<R>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// True when `webview` is the content of its own window, not an embedded child.
pub fn is_window_content<R: Runtime>(webview: &Webview<R>) -> bool {
    webview.label() == webview.window().label()
}

/// Close embedded child WebViews when the app exits.
///
/// `tauri-plugin-window-state` saves geometry on exit through
/// `webview_windows()`, which omits a window that still has a child. Register
/// this plugin before it.
#[cfg(all(
    feature = "desktop",
    not(any(target_os = "android", target_os = "ios"))
))]
pub fn release_embedded_on_exit<R: Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("embedded-webview-release")
        .on_event(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                for webview in app.webviews().into_values() {
                    if !is_window_content(&webview) {
                        if let Err(error) = webview.close() {
                            log::warn!(target: "agentero::op", "embedded webview close failed: {error}");
                        }
                    }
                }
            }
        })
        .build()
}

impl<'de, R: Runtime> CommandArg<'de, R> for AppWebview<R> {
    fn from_command(command: CommandItem<'de, R>) -> Result<Self, InvokeError> {
        let webview = Webview::from_command(command)?;
        if is_window_content(&webview) {
            Ok(Self(webview))
        } else {
            Err(InvokeError::from("embedded_webview_not_allowed"))
        }
    }
}

/// Injected by the Host, so it is not part of the TypeScript signature.
#[cfg(feature = "desktop")]
impl<R: Runtime> specta::function::FunctionArg for AppWebview<R> {
    fn to_datatype(_: &mut specta::Types) -> Option<specta::datatype::DataType> {
        None
    }
}

/// The proxy snapshot applied to the shared WebView2 environment.
///
/// WebView2 rejects a new WebView if its environment options differ from the
/// running environment that uses the same data directory. Keep one snapshot
/// for the process and apply it to every configured and dynamically created
/// WebView, while retaining the existing persistent profile.
#[derive(Clone, Default)]
pub struct WebviewProxyConfig {
    snapshot: Arc<RwLock<WebviewProxySnapshot>>,
}

#[derive(Clone, Default)]
struct WebviewProxySnapshot {
    proxy_url: Option<Url>,
    webkit_proxy_url: Option<Url>,
    claude_proxy_url: Option<Url>,
    webkit_profile_dir: Option<PathBuf>,
    webrtc_enabled: bool,
}

impl WebviewProxyConfig {
    pub fn new(proxy_url: Option<Url>) -> Self {
        Self {
            snapshot: Arc::new(RwLock::new(WebviewProxySnapshot {
                proxy_url,
                ..WebviewProxySnapshot::default()
            })),
        }
    }

    pub fn update_webkit(
        &self,
        webkit_proxy_url: Option<Url>,
        claude_proxy_url: Option<Url>,
        profile_dir: Option<PathBuf>,
        webrtc_enabled: bool,
    ) {
        if let Ok(mut snapshot) = self.snapshot.write() {
            snapshot.webkit_proxy_url = webkit_proxy_url;
            snapshot.claude_proxy_url = claude_proxy_url;
            snapshot.webkit_profile_dir = profile_dir;
            snapshot.webrtc_enabled = webrtc_enabled;
        }
    }

    fn snapshot(&self) -> WebviewProxySnapshot {
        self.snapshot
            .read()
            .map(|snapshot| snapshot.clone())
            .unwrap_or_default()
    }

    pub fn webrtc_enabled(&self) -> bool {
        self.snapshot().webrtc_enabled
    }

    pub fn apply<'a, R: Runtime, M: Manager<R>>(
        &self,
        mut builder: WebviewWindowBuilder<'a, R, M>,
    ) -> WebviewWindowBuilder<'a, R, M> {
        let snapshot = self.snapshot();
        if let Some(proxy_url) = &snapshot.proxy_url {
            builder = builder.proxy_url(proxy_url.clone());
        }
        builder
    }

    /// Apply the same snapshot to an embedded child WebView.
    pub fn apply_webview<R: Runtime>(&self, mut builder: WebviewBuilder<R>) -> WebviewBuilder<R> {
        let snapshot = self.snapshot();
        if let Some(proxy_url) = &snapshot.proxy_url {
            builder = builder.proxy_url(proxy_url.clone());
        }
        builder
    }

    /// Apply the Linux WebKitGTK-only profile for an embedded AI site. The
    /// profile has its own WebKit network context, so its proxy cannot change
    /// the main window, PDF viewer, system proxy or other applications.
    pub fn apply_chat_webview<R: Runtime>(
        &self,
        label: &str,
        mut builder: WebviewBuilder<R>,
    ) -> WebviewBuilder<R> {
        let snapshot = self.snapshot();
        let proxy_url = if label == "claude-sidebar" {
            snapshot.claude_proxy_url.or(snapshot.webkit_proxy_url)
        } else {
            snapshot.webkit_proxy_url
        };
        if let Some(proxy_url) = proxy_url {
            builder = builder.proxy_url(proxy_url);
        }
        if let Some(profile_dir) = snapshot.webkit_profile_dir {
            builder = builder.data_directory(profile_dir.join(label));
        }
        builder
    }
}
