//! Reclaim idle Linux chat children while the main WebKit context stays alive.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use gtk::prelude::{Cast, GtkApplicationExt, GtkWindowExt, WidgetExt};
use tauri::{Manager, Runtime, Url, Webview};
use tokio_util::sync::CancellationToken;
use webkit2gtk::{glib::prelude::ObjectExt, WebViewExt};

use super::commands::{eval_chatgpt_script, ChatSidebarSite, CHATGPT_WEBVIEW_OPEN_LOCK};

const IDLE_TIMEOUT: Duration = Duration::from_secs(120);
const RETRY_DELAY: Duration = Duration::from_secs(15);
const CONFIRM_DELAY: Duration = Duration::from_secs(2);
const PROBE_MAX_AGE: Duration = Duration::from_secs(3);

static CHATGPT: Mutex<SiteState> = Mutex::new(SiteState::new());
static CLAUDE: Mutex<SiteState> = Mutex::new(SiteState::new());
static GEMINI: Mutex<SiteState> = Mutex::new(SiteState::new());

struct SiteState {
    instance: u64,
    revision: u64,
    native_ready: bool,
    pending_actions: usize,
    hidden: Option<CancellationToken>,
    resume_url: Option<Url>,
}

impl SiteState {
    const fn new() -> Self {
        Self {
            instance: 0,
            revision: 0,
            native_ready: false,
            pending_actions: 0,
            hidden: None,
            resume_url: None,
        }
    }

    fn show(&mut self) {
        self.revision += 1;
        if let Some(hidden) = self.hidden.take() {
            hidden.cancel();
        }
    }

    fn hide(&mut self) -> Option<CancellationToken> {
        if self.hidden.is_some() {
            return None;
        }
        let hidden = CancellationToken::new();
        self.hidden = Some(hidden.clone());
        Some(hidden)
    }

    fn probe_revision(&self, instance: u64) -> Option<u64> {
        (self.instance == instance
            && self.native_ready
            && self.pending_actions == 0
            && self.hidden.is_some())
        .then_some(self.revision)
    }

    fn invalidate_instance(&mut self) {
        self.show();
        self.instance += 1;
        self.native_ready = false;
    }
}

fn state(site: ChatSidebarSite) -> std::sync::MutexGuard<'static, SiteState> {
    let state = match site {
        ChatSidebarSite::Chatgpt => &CHATGPT,
        ChatSidebarSite::Claude => &CLAUDE,
        ChatSidebarSite::Gemini => &GEMINI,
    };
    state.lock().expect("chat sidebar lifecycle lock poisoned")
}

pub(super) fn show(site: ChatSidebarSite) {
    state(site).show();
}

pub(super) fn close(site: ChatSidebarSite) {
    let mut state = state(site);
    state.invalidate_instance();
    state.resume_url = None;
}

pub(super) fn start_instance(site: ChatSidebarSite) -> (u64, Option<Url>) {
    let mut state = state(site);
    state.invalidate_instance();
    (state.instance, state.resume_url.clone())
}

pub(super) fn opened(site: ChatSidebarSite) {
    state(site).resume_url = None;
}

pub(super) fn navigated(site: ChatSidebarSite, instance: u64) {
    let mut state = state(site);
    if state.instance == instance {
        state.revision += 1;
    }
}

pub(super) fn initialization_script(site: ChatSidebarSite) -> String {
    let config = match site {
        ChatSidebarSite::Chatgpt => ("chatgpt", "https://chatgpt.com"),
        ChatSidebarSite::Claude => ("claude", "https://claude.ai"),
        ChatSidebarSite::Gemini => ("gemini", "https://gemini.google.com"),
    };
    let script = include_str!("chat-sidebar-idle.js");
    format!("{script}({:?}, {:?});", config.0, config.1)
}

pub(super) fn watch_file_chooser<R: Runtime>(
    webview: &Webview<R>,
    site: ChatSidebarSite,
    instance: u64,
) {
    let _ = webview.with_webview(move |platform| {
        let mut state = state(site);
        if state.instance != instance {
            return;
        }
        platform
            .inner()
            .connect_run_file_chooser(move |_, request| {
                let pending = PendingAction::begin(site);
                // WebKit retains the request while its chooser is open. Observe its
                // disposal without handling the signal or holding the request open.
                let _ = request.add_weak_ref_notify(move || drop(pending));
                false
            });
        state.native_ready = true;
    });
}

/// Pin the existing view throughout a page operation dispatched by Agentero.
pub(super) struct PendingAction {
    site: ChatSidebarSite,
    _open_guard: Option<tokio::sync::MutexGuard<'static, ()>>,
}

impl PendingAction {
    fn begin(site: ChatSidebarSite) -> Self {
        let mut state = state(site);
        state.pending_actions += 1;
        state.revision += 1;
        Self {
            site,
            _open_guard: None,
        }
    }

    pub(super) async fn chatgpt() -> Self {
        let open_guard = CHATGPT_WEBVIEW_OPEN_LOCK.lock().await;
        let mut pending = Self::begin(ChatSidebarSite::Chatgpt);
        pending._open_guard = Some(open_guard);
        pending
    }
}

impl Drop for PendingAction {
    fn drop(&mut self) {
        let mut state = state(self.site);
        state.pending_actions -= 1;
        state.revision += 1;
    }
}

pub(super) fn hide<R: Runtime>(webview: &Webview<R>, site: ChatSidebarSite) {
    let mut state = state(site);
    let Some(hidden) = state.hide() else { return };
    let instance = state.instance;
    let webview = webview.clone();
    tauri::async_runtime::spawn(async move {
        tokio::select! {
            _ = hidden.cancelled() => (),
            _ = reclaim_when_idle(webview, site, instance) => (),
        }
    });
}

async fn reclaim_when_idle<R: Runtime>(webview: Webview<R>, site: ChatSidebarSite, instance: u64) {
    tokio::time::sleep(IDLE_TIMEOUT).await;
    loop {
        let revision = state(site).probe_revision(instance);
        if let Some(revision) = revision {
            if let Some(url) = probe(&webview, site).await {
                // Confirm twice so a disappearing progress control or a
                // partially hydrated route cannot immediately close the child.
                tokio::time::sleep(CONFIRM_DELAY).await;
                let started = Instant::now();
                if probe(&webview, site).await.as_ref() == Some(&url)
                    && reclaim(&webview, site, instance, revision, url, started).await
                {
                    return;
                }
            }
        }
        tokio::time::sleep(RETRY_DELAY).await;
    }
}

async fn probe<R: Runtime>(webview: &Webview<R>, site: ChatSidebarSite) -> Option<Url> {
    let url = webview.url().ok()?;
    if !restorable(site, &url) {
        return None;
    }
    let confirmed: bool = eval_chatgpt_script(
        webview,
        format!(
            "globalThis.__agenteroChatCanReclaim?.({}) ?? false",
            serde_json::json!(url.as_str())
        ),
    )
    .await?;
    confirmed.then_some(url)
}

fn restorable(site: ChatSidebarSite, url: &Url) -> bool {
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return false;
    }
    let id = |value: &str| {
        !value.is_empty()
            && value.len() <= 256
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    };
    let Some(path) = url.path().strip_prefix('/') else {
        return false;
    };
    let path: Vec<_> = path.split('/').collect();
    match (site, url.host_str(), path.as_slice()) {
        (ChatSidebarSite::Chatgpt, Some("chatgpt.com"), [""]) => true,
        (ChatSidebarSite::Chatgpt, Some("chatgpt.com"), ["c", chat]) => id(chat),
        (ChatSidebarSite::Chatgpt, Some("chatgpt.com"), ["g", project, "c", chat]) => {
            project.starts_with("g-") && id(project) && id(chat)
        }
        (ChatSidebarSite::Claude, Some("claude.ai"), ["new"]) => true,
        (ChatSidebarSite::Claude, Some("claude.ai"), ["chat", chat]) => id(chat),
        (ChatSidebarSite::Gemini, Some("gemini.google.com"), ["app"]) => true,
        (ChatSidebarSite::Gemini, Some("gemini.google.com"), ["app", chat]) => id(chat),
        _ => false,
    }
}

async fn reclaim<R: Runtime>(
    webview: &Webview<R>,
    site: ChatSidebarSite,
    instance: u64,
    revision: u64,
    url: Url,
    probe_started: Instant,
) -> bool {
    let open_guard = CHATGPT_WEBVIEW_OPEN_LOCK.lock().await;
    let (send, receive) = tokio::sync::oneshot::channel();
    let child = webview.clone();
    if webview
        .run_on_main_thread(move || {
            // Keep the native check and removal in one GTK callback, after
            // Wry has released its borrow of the platform view.
            let _open_guard = open_guard;
            let eligible = probe_started.elapsed() <= PROBE_MAX_AGE
                && !has_native_popup(&child)
                && native_idle(&child, &url)
                && state(site).probe_revision(instance) == Some(revision);
            let closed = if eligible {
                match child.close() {
                    Ok(()) => {
                        let mut state = state(site);
                        state.invalidate_instance();
                        state.resume_url = Some(url);
                        log::info!(target: "agentero::window", "chat sidebar reclaimed site={}", site.label());
                        true
                    }
                    Err(error) => {
                        log::warn!(target: "agentero::window", "chat sidebar reclaim failed site={}: {error}", site.label());
                        false
                    }
                }
            } else {
                false
            };
            let _ = send.send(closed);
        })
        .is_err()
    {
        return false;
    }
    receive.await.unwrap_or(false)
}

fn native_idle<R: Runtime>(webview: &Webview<R>, url: &Url) -> bool {
    let (send, receive) = std::sync::mpsc::channel();
    let url = url.clone();
    if webview
        .with_webview(move |platform| {
            let native = platform.inner();
            let _ = send.send(
                !native.is_visible()
                    && !native.is_loading()
                    && native.uri().as_deref() == Some(url.as_str()),
            );
        })
        .is_err()
    {
        return false;
    }
    receive.try_recv().unwrap_or(false)
}

fn has_native_popup<R: Runtime>(webview: &Webview<R>) -> bool {
    let Ok(parent) = webview.window().gtk_window() else {
        return true;
    };
    let Some(application) = parent.application() else {
        return true;
    };
    let managed: Vec<_> = webview
        .app_handle()
        .windows()
        .into_values()
        .filter_map(|window| window.gtk_window().ok())
        .collect();
    // WebKit's default OAuth popup is a GTK application window outside Tauri's
    // window registry. Keep the opener while such a window exists.
    application.windows().into_iter().any(|window| {
        !managed
            .iter()
            .any(|managed| managed.upcast_ref::<gtk::Window>() == &window)
    })
}
