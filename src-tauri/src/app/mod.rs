//! Application assembly: plugins, managed state, setup, and event wiring.

#[cfg(target_os = "android")]
pub(crate) mod android_storage;
#[cfg(target_os = "android")]
mod android_theme;
// Bindings are exported on desktop only; mobile builds leave out the commands it collects.
#[cfg(all(
    any(test, feature = "bindings-export"),
    not(any(target_os = "android", target_os = "ios"))
))]
pub(crate) mod bindings_test;
// `pub(crate)`: the mirror-shape anti-drift tests live in the owning modules
// of the private payload structs and reference the mirrors from here. Test
// builds only — the module does not exist otherwise.
pub(crate) mod command_util;
#[cfg(any(test, feature = "bindings-export"))]
pub(crate) mod events_contract;
mod handlers;
pub(crate) mod logging;
pub mod menu;
#[cfg(not(target_os = "ios"))]
pub(crate) mod sidebar_browser;
pub mod vault_session;

#[cfg(not(target_os = "ios"))]
pub mod finder_service;
#[cfg(not(target_os = "ios"))]
pub mod open_with;
pub use crate::features::open_request;
#[cfg(not(target_os = "ios"))]
pub mod terminal;
#[cfg(not(target_os = "ios"))]
pub mod window;

use crate::features::agent::{AgentRegistry, AgentRunController};
use crate::features::markdown::wiki::WikiIndexState;
use crate::features::system::settings::AppSettingsStore;
use crate::features::vault::rename::ExternalRenameRepairStore;
#[cfg(not(target_os = "ios"))]
use crate::features::vault::watcher::FsWatchController;
#[cfg(not(target_os = "ios"))]
use crate::integration::connector::ConnectorController;
#[cfg(not(target_os = "ios"))]
use crate::integration::mcp::tunnel::McpTunnelController;
#[cfg(not(target_os = "ios"))]
use crate::integration::mcp::McpController;
#[cfg(not(target_os = "ios"))]
use crate::integration::remote::RemoteRegistry;
// Used on every platform: the exit handler shuts down the agent warm pool.
use std::sync::Arc;
use std::time::Instant;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tauri::Emitter;
use tauri::Manager;

#[cfg(not(target_os = "ios"))]
static SERVICE_SETTINGS_CHANGED: std::sync::OnceLock<tokio::sync::watch::Sender<()>> =
    std::sync::OnceLock::new();

#[cfg(not(target_os = "ios"))]
pub(crate) fn reconcile_service_settings() {
    if let Some(changes) = SERVICE_SETTINGS_CHANGED.get() {
        changes.send_replace(());
    }
}

#[cfg(windows)]
fn webview_proxy_url(settings_store: &AppSettingsStore) -> Option<tauri::Url> {
    let (enabled, configured) = settings_store.network_proxy_config();
    if !enabled {
        // Let WebView2 use the Windows proxy configuration directly. Passing
        // a single resolved URL here would discard PAC rules, per-protocol
        // endpoints, and the system bypass list.
        return None;
    }
    let proxy = configured;
    let mut url = match tauri::Url::parse(&proxy) {
        Ok(url) => url,
        Err(_) => {
            log::warn!(
                target: "agentero::window",
                "webview proxy ignored reason=invalid_url"
            );
            return None;
        }
    };
    if url.scheme() == "socks5h" && url.set_scheme("socks5").is_err() {
        log::warn!(
            target: "agentero::window",
            "webview proxy ignored reason=unsupported_scheme"
        );
        return None;
    }
    if !matches!(url.scheme(), "http" | "socks5") {
        log::warn!(
            target: "agentero::window",
            "webview proxy ignored reason=unsupported_scheme"
        );
        return None;
    }
    if url.port().is_none() {
        // tauri-runtime-wry constructs its WebView2 proxy endpoint from
        // `Url::port()`. Default ports are normalized away by the URL parser,
        // so accepting one here would produce a malformed `host:` value.
        log::warn!(
            target: "agentero::window",
            "webview proxy ignored reason=missing_non_default_port"
        );
        return None;
    }
    Some(url)
}

#[cfg(target_os = "linux")]
fn parse_webview_proxy_url(proxy: &str) -> Option<tauri::Url> {
    let mut url = tauri::Url::parse(proxy.trim()).ok()?;
    if url.scheme() == "socks5h" {
        url.set_scheme("socks5").ok()?;
    }
    if !matches!(url.scheme(), "http" | "socks5")
        || url.port().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    Some(url)
}

#[cfg(target_os = "linux")]
fn update_webkit_proxy_config(
    config: &crate::core::webview::WebviewProxyConfig,
    settings: &agentero_core::settings_schema::AppSettings,
) {
    let webkit_proxy = settings
        .webkit_proxy_enabled
        .then(|| parse_webview_proxy_url(&settings.webkit_proxy_url))
        .flatten();
    let claude_proxy = settings
        .claude_proxy_enabled
        .then(|| parse_webview_proxy_url(&settings.claude_proxy_url))
        .flatten();
    let profile_dir = (webkit_proxy.is_some() || claude_proxy.is_some())
        .then(|| crate::core::paths::agentero_data_dir().join("webkit-profiles"));
    config.update_webkit(
        webkit_proxy,
        claude_proxy,
        profile_dir,
        settings.webkit_webrtc_policy == "allow",
    );
}

fn migrate_legacy_agent_proxy(settings_store: &AppSettingsStore, agents: &AgentRegistry) {
    if settings_store.network_proxy_config().0 {
        return;
    }
    let Ok((enabled, url)) = agents.proxy_settings() else {
        return;
    };
    if !enabled {
        return;
    }
    let Ok(result) = settings_store.get() else {
        return;
    };
    let mut settings = result.settings;
    settings.network_proxy_enabled = true;
    settings.network_proxy_url = url;
    if let Err(error) = settings_store.set(settings) {
        log::warn!(
            target: "agentero::window",
            "legacy agent proxy migration failed error={error}"
        );
    }
}

fn load_settings_state() -> (
    AppSettingsStore,
    AgentRegistry,
    crate::features::jobs::JobCenter,
) {
    let settings = AppSettingsStore::load();
    let agents = AgentRegistry::load();
    migrate_legacy_agent_proxy(&settings, &agents);
    let center = crate::features::jobs::JobCenter::with_layout_backend(&settings.layout_backend())
        .with_import_concurrency(settings.batch_import_concurrency())
        .with_layout_translate_concurrency(settings.auto_translate_import_concurrency());
    (settings, agents, center)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let run_start = Instant::now();
    let run_epoch_ms = std::time::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .as_millis();
    // Both ring and aws-lc-rs backends exist in the dependency tree; rustls
    // panics at connect time unless a process-wide default is installed.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut builder = tauri::Builder::default();
    if let Some(script) = agentero_core::perf::init_script() {
        builder = builder.append_invoke_initialization_script(script);
    }

    // Single-instance must be the first plugin so second-instance argv (deep
    // links on Windows/Linux) is forwarded before other plugins run.
    // Perf runs skip it so a measurement process does not attach to the
    // already-open app.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if !agentero_core::perf::enabled() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            // On Windows the sender waits in WM_COPYDATA until this callback returns.
            let app = app.clone();
            tauri::async_runtime::spawn_blocking(move || {
                if !crate::app::open_request::handle_argv_urls(&app, &argv) {
                    crate::app::open_request::focus_main_window(&app);
                }
            });
        }));
    }

    #[cfg(windows)]
    {
        builder = builder.plugin(window::pinch_zoom::init());
    }

    builder = builder
        .register_asynchronous_uri_scheme_protocol("agentero-arxiv", |_ctx, request, responder| {
            crate::features::paper::discovery::proxy::arxiv::handle(request, responder);
        })
        .register_asynchronous_uri_scheme_protocol("agentero-model", |_ctx, request, responder| {
            crate::features::paper::analyze::layout::model_assets::handle_model_uri(
                request, responder,
            );
        })
        .register_asynchronous_uri_scheme_protocol(
            "agentero-coolpapers",
            |_ctx, request, responder| {
                crate::features::paper::discovery::coolpapers::proxy::handle(request, responder);
            },
        )
        .register_asynchronous_uri_scheme_protocol(
            "agentero-modelscope",
            |_ctx, request, responder| {
                crate::features::paper::discovery::proxy::modelscope::handle(request, responder);
            },
        )
        .register_asynchronous_uri_scheme_protocol("agentero-pwc", |_ctx, request, responder| {
            crate::features::paper::discovery::proxy::pwc::handle(request, responder);
        })
        .register_asynchronous_uri_scheme_protocol("agentero-web", |_ctx, request, responder| {
            crate::features::web::proxy::handle(request, responder);
        })
        .register_asynchronous_uri_scheme_protocol("agentero-html", |ctx, request, responder| {
            crate::features::web::html_preview::handle(
                ctx.app_handle().clone(),
                request,
                responder,
            );
        })
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_deep_link::init())
        .plugin(logging::build_log_plugin().build());

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        builder = builder
            .plugin(tauri_plugin_updater::Builder::new().build())
            .plugin(tauri_plugin_process::init())
            // Must precede window-state, which skips a window with a child
            // WebView when it saves on exit.
            .plugin(crate::core::webview::release_embedded_on_exit())
            // Only the main window remembers geometry; settings / feature /
            // doc popouts keep their own fixed sizes.
            .plugin(
                tauri_plugin_window_state::Builder::default()
                    .with_state_flags(
                        tauri_plugin_window_state::StateFlags::SIZE
                            | tauri_plugin_window_state::StateFlags::POSITION
                            | tauri_plugin_window_state::StateFlags::MAXIMIZED,
                    )
                    .with_filter(|label| label == "main")
                    .build(),
            );
    }

    #[cfg(not(target_os = "android"))]
    let (settings_store, agent_registry, job_center) = load_settings_state();
    #[cfg(windows)]
    let webview_proxy = webview_proxy_url(&settings_store);
    #[cfg(not(windows))]
    let webview_proxy = None;
    let webview_proxy_config = crate::core::webview::WebviewProxyConfig::new(webview_proxy.clone());
    #[cfg(target_os = "linux")]
    if let Ok(snapshot) = settings_store.get() {
        update_webkit_proxy_config(&webview_proxy_config, &snapshot.settings);
    }
    #[cfg(not(target_os = "android"))]
    {
        builder = builder
            .manage(settings_store)
            .manage(agent_registry)
            .manage(job_center);
    }
    #[cfg(target_os = "android")]
    {
        builder = builder
            .plugin(android_theme::init())
            .plugin(android_storage::init());
    }
    builder = builder
        .manage(AgentRunController::new())
        .manage(crate::features::agent::team::TeamService::new())
        .manage(std::sync::Arc::new(
            crate::features::writing::review::ReviewService::new(),
        ))
        .manage(std::sync::Arc::new(
            crate::features::agent::session::pool::AgentWarmPool::new(),
        ))
        .manage(std::sync::Arc::new(
            crate::features::agent::session::query::AgentQueryPool::new(),
        ))
        .manage(crate::features::agent::AgentWarmGate::new())
        .manage(crate::features::agent::PermissionGate::new())
        .manage(crate::features::agent::ElicitationGate::new())
        .manage(crate::features::agent::AskUserGate::new())
        .manage(crate::integration::bridge::BridgeController::new())
        .manage(crate::features::paper::catalog::CapsCache::new())
        .manage(crate::app::vault_session::VaultHolders::new())
        .manage(WikiIndexState::new())
        .manage(crate::features::vault::doctor::DoctorDirtyPathsState::default())
        .manage(ExternalRenameRepairStore::new())
        .manage(crate::integration::sync::SyncService::default())
        .manage(crate::app::open_request::PendingVaultOpen::new())
        .manage(crate::app::open_request::PendingUiRequest::new())
        .manage(webview_proxy_config)
        .manage(crate::features::web::html_preview::HtmlPreviewGrants::default());

    #[cfg(feature = "desktop")]
    {
        builder = builder
            .manage(crate::app::open_request::PendingDesktopActions::default())
            .manage(crate::app::open_request::RecentUiDeliveries::default());
    }

    #[cfg(not(target_os = "ios"))]
    {
        // Remote vault sessions are consumed by features (agent / import /
        // trash) through inversion traits defined in the features themselves;
        // register the registry both concretely (integration commands) and as
        // each trait object (feature commands).
        let remote_registry = Arc::new(RemoteRegistry::new());
        builder = builder
            .manage(FsWatchController::new())
            .manage(crate::features::paper::ingest::IngestQueue::default())
            .manage(Arc::new(ConnectorController::new()))
            .manage(crate::integration::word::WordController::default())
            .manage(Arc::new(McpController::new()))
            .manage(Arc::new(McpTunnelController::new()))
            .manage(remote_registry.clone())
            .manage(remote_registry.clone() as Arc<dyn crate::features::agent::RemoteAgentHosts>)
            .manage(
                remote_registry.clone() as Arc<dyn crate::features::paper::import::RemoteImportOps>
            )
            .manage(
                remote_registry
                    as Arc<dyn crate::features::vault::trash::remote_ops::RemoteTrashOps>,
            );
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        builder = builder
            .manage(crate::features::system::updater::UpdateState::default())
            .manage(Arc::new(crate::core::telemetry::Telemetry::new()))
            .manage(crate::features::rtex::RtexSessions::new());
    }

    builder = handlers::attach_handlers(builder);

    #[cfg(not(target_os = "ios"))]
    {
        builder = builder.on_page_load(move |webview, payload| {
            // An embedded child page must not reveal its host window.
            if matches!(payload.event(), tauri::webview::PageLoadEvent::Finished)
                && crate::core::webview::is_window_content(webview)
            {
                // The HTML boot shell is ready now; reveal it while React hydrates.
                // On Linux/GTK, calling show() on an already-visible window can
                // corrupt the native titlebar hit-test (buttons become dead until
                // a resize/double-click). Only show if currently hidden.
                let win = webview.window();
                let was_visible = win.is_visible().unwrap_or(false);
                let visible = was_visible || win.show().is_ok();
                if webview.label() == "main" {
                    log::info!(
                        target: "agentero::op",
                        "boot stage=main-page-finished since_run_ms={} visible={} already_visible={}",
                        run_start.elapsed().as_millis(),
                        visible,
                        was_visible
                    );
                }
            }
        });
    }

    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        builder = builder
            .manage(crate::features::agent::delegate::DelegateBridge::new())
            .manage(crate::integration::plugins::PluginManager::default())
            .manage(crate::integration::plugins::online::OnlinePlugins::default());
    }

    builder = builder.setup(move |app| {
        #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
        {
            use crate::features::paper::discovery::recommend::managed_embedding::ManagedEmbedding;
            app.manage(ManagedEmbedding::default());
            ManagedEmbedding::restore(app.handle());
        }
        #[cfg(target_os = "android")]
        {
            // Android's process CWD is read-only. Initialize the sandbox roots
            // before loading stores or serving requests that use the cache.
            agentero_core::paths::init_android_paths(
                app.path().app_config_dir()?,
                app.path().app_data_dir()?,
                app.path().app_cache_dir()?,
            )?;
            let (settings, agents, center) = load_settings_state();
            app.manage(settings);
            app.manage(agents);
            app.manage(center);
        }
        #[cfg(any(target_os = "ios", target_os = "android"))]
        crate::integration::bridge::install_client(app)?;
        logging::init_error_timeline(app.handle());
        #[cfg(target_os = "linux")]
        if let Some(main) = app.get_webview("main") {
            window::webkit_recovery::install(&main)?;
            window::linux::configure_main_webview(&main)?;
        }
        #[cfg(target_os = "linux")]
        if let Some(main) = app.get_window("main") {
            sidebar_browser::prepare_window(&main);
        }
        let setup = crate::core::log_util::OpTimer::start_with(
            "app_setup",
            format!("since_run_ms={}", run_start.elapsed().as_millis()),
        );
        // Bundled ACP adapter tier (offline fallback): record the packaged
        // adapters root before any catalog scan / spawn path can consult it.
        crate::features::agent::registry::bundled::init(app.handle());
        crate::features::agent::acp::launch::init_process_wrapper();
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        app.state::<Arc<crate::features::agent::delegate::DelegateBridge>>()
            .start(app.handle().clone());
        // JobCenter runner registry: business domains own their executors and
        // register them here at assembly time (P2 runner-registry refactor).
        // JobCenter itself lives in features/jobs, alongside the domains it
        // schedules.
        {
            let center = app.state::<crate::features::jobs::JobCenter>();
            crate::features::paper::analyze::refs::register_job_runners(&center);
            crate::features::paper::import::job_runners::register_job_runners(&center);
            crate::features::paper::analyze::layout::model_assets::register_job_runners(&center);
            crate::features::compile::register_job_runners(&center);
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            crate::features::jev::register_job_runners(&center);
            let handle = app.handle().clone();
            center.set_layout_backend_source(move || {
                handle.state::<AppSettingsStore>().layout_backend()
            });
            // Deep agentero-core pollers (pdf parse, asset downloads, citing
            // scans) check cancellation through the JobCenter task-id registry.
            crate::core::cancel::install_cancel_probe(crate::features::jobs::is_task_cancelled);
        }
        // Shared System One provider for the smart-highlight stream.
        app.manage(crate::features::decision::build_provider(
            app.handle().clone(),
        ));
        let settings_store = app.state::<AppSettingsStore>();
        let agents = app.state::<AgentRegistry>();
        let settings = settings_store
            .get()
            .map(|result| result.settings)
            .unwrap_or_default();
        // Settings-change reactions: domains subscribe at assembly time, so
        // the settings feature stays schema-agnostic with no edges into
        // agent/connector/import/jobs (P2-18 settings-layer refactor; mirrors
        // the JobCenter runner-registry pattern). The legacy Agent proxy is
        // migrated when the stores load, before WebView creation on Windows.
        {
            let handle = app.handle().clone();
            settings_store.subscribe(move |s| {
                let _ = handle
                    .state::<AgentRegistry>()
                    .set_proxy(s.network_proxy_enabled, s.network_proxy_url.clone());
            });
            #[cfg(target_os = "linux")]
            {
                let config = app
                    .state::<crate::core::webview::WebviewProxyConfig>()
                    .inner()
                    .clone();
                settings_store.subscribe(move |s| {
                    update_webkit_proxy_config(&config, s);
                });
            }
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            {
                let handle = app.handle().clone();
                settings_store.subscribe(move |_s| {
                    crate::features::paper::import::refresh_parser_config(
                        &handle.state::<AppSettingsStore>(),
                    );
                });
            }
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            {
                let handle = app.handle().clone();
                let (changes, mut receiver) = tokio::sync::watch::channel(());
                let _ = SERVICE_SETTINGS_CHANGED.set(changes.clone());
                settings_store.subscribe(move |_| {
                    changes.send_replace(());
                });
                tauri::async_runtime::spawn(async move {
                    while receiver.changed().await.is_ok() {
                        let Ok(snapshot) = handle.state::<AppSettingsStore>().get() else {
                            continue;
                        };
                        let s = snapshot.settings;
                        let connector =
                            Arc::clone(handle.state::<Arc<ConnectorController>>().inner());
                        if !s.connector_enabled && connector.status().enabled {
                            connector.set_enabled(false).await;
                        }
                        if connector.status().port != s.connector_port {
                            connector.set_port(s.connector_port).await;
                        }
                        if s.connector_enabled && !connector.status().enabled {
                            connector.set_enabled(true).await;
                        }
                        let ctrl = Arc::clone(handle.state::<Arc<McpController>>().inner());
                        let tunnel = Arc::clone(handle.state::<Arc<McpTunnelController>>().inner());
                        let translator =
                            crate::features::paper::import::DEFAULT_TRANSLATOR_BASE_URL.to_string();
                        ctrl.set_translator_url(Some(translator));
                        ctrl.set_paper_note_mode(s.paper_note_mode.clone());
                        if !s.mcp_enabled && (ctrl.status().enabled || tunnel.is_running()) {
                            crate::integration::mcp::commands::apply_enabled(&ctrl, &tunnel, false)
                                .await;
                        }
                        if ctrl.port() != s.mcp_port {
                            crate::integration::mcp::commands::apply_port(&ctrl, s.mcp_port).await;
                        }
                        if s.mcp_enabled && !ctrl.status().enabled {
                            crate::integration::mcp::commands::apply_enabled(&ctrl, &tunnel, true)
                                .await;
                        }
                        let mcp_url = format!("http://127.0.0.1:{}/mcp", s.mcp_port);
                        tunnel.mcp_url_changed(mcp_url).await;
                    }
                });
            }
            {
                let handle = app.handle().clone();
                settings_store.subscribe(move |s| {
                    let center = handle
                        .state::<crate::features::jobs::JobCenter>()
                        .inner()
                        .clone();
                    let backend = s.layout.backend.clone();
                    let import_cap = s.batch_import_concurrency.max(1) as usize;
                    // Out-of-range background-translation caps fall back to 1
                    // instead of parking papers forever.
                    let translate_cap = s.translate.auto_translate_import_concurrency.clamp(
                        1,
                        crate::features::system::settings::MAX_AUTO_TRANSLATE_IMPORT_CONCURRENCY,
                    ) as usize;
                    let app = handle.clone();
                    tauri::async_runtime::spawn(async move {
                        center.apply_layout_backend(&backend).await;
                        center.apply_import_concurrency(import_cap).await;
                        center
                            .apply_layout_translate_concurrency(translate_cap)
                            .await;
                        center.drain_and_spawn(&app).await;
                    });
                });
            }
        }
        crate::core::http::configure_proxy(
            settings.network_proxy_enabled,
            &settings.network_proxy_url,
        )?;
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        crate::features::system::settings::watcher::spawn(app.handle().clone());
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        crate::features::agent::registry::watcher::spawn(app.handle().clone());
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        crate::integration::plugins::spawn_watcher(app.handle().clone());
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        crate::features::paper::import::refresh_parser_config(&settings_store);
        let _ = agents.set_proxy(
            settings.network_proxy_enabled,
            settings.network_proxy_url.clone(),
        );
        // Prefetch PP-DocLayoutV3 into XDG as a JobCenter `modelDownload` job;
        // the tasks-panel projection shows progress, concurrent triggers dedupe.
        // Perf runs skip it so a startup measurement is not mixed with a download.
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        if !agentero_core::perf::enabled() {
            crate::features::paper::analyze::layout::model_assets::spawn_background_download(
                app.handle().clone(),
            );
        }
        // Native menu is macOS-only; the renderer re-syncs the locale on mount.
        #[cfg(target_os = "macos")]
        {
            menu::setup(app.handle())?;
            if let Some(main_win) = app.get_window("main") {
                window::commands::enable_window_tiling(&main_win);
            }
        }
        // Ensure registry is loaded early.
        let _ = app.state::<AgentRegistry>();
        let _ = app.state::<WikiIndexState>();
        let _ = app.state::<crate::features::vault::doctor::DoctorDirtyPathsState>();
        let _ = app.state::<ExternalRenameRepairStore>();
        #[cfg(not(target_os = "ios"))]
        {
            let connector = app.state::<Arc<ConnectorController>>();
            connector.set_app_handle(app.handle().clone());
            let remote = app.state::<Arc<RemoteRegistry>>();
            connector.set_remote_registry(Arc::clone(&remote));
        }
        #[cfg(not(target_os = "ios"))]
        {
            let mcp = app.state::<Arc<McpController>>();
            crate::integration::mcp::attach_app(&mcp, app.handle().clone());
            mcp.set_translator_url(Some(
                crate::features::paper::import::DEFAULT_TRANSLATOR_BASE_URL.to_string(),
            ));
            mcp.set_paper_note_mode(settings.paper_note_mode.clone());
        }
        #[cfg(not(target_os = "ios"))]
        {
            let tunnel = app.state::<Arc<McpTunnelController>>();
            tunnel.set_app_handle(app.handle().clone());
            #[cfg(not(target_os = "android"))]
            tunnel.schedule_startup_sweep();
        }
        log::info!(
            target: "agentero::op",
            "op start app_ready debug={} since_run_ms={}",
            cfg!(debug_assertions),
            run_start.elapsed().as_millis()
        );

        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        if !agentero_core::perf::enabled() {
            let telemetry = Arc::clone(
                app.state::<Arc<crate::core::telemetry::Telemetry>>()
                    .inner(),
            );
            // Registry-only read (no PATH probing), safe on the setup path.
            let agent_summary = agents.telemetry_summary();
            // Assemble the start context here so core::telemetry stays free
            // of upward edges into features (settings / agent).
            let start_ctx = crate::core::telemetry::TelemetryStartContext {
                telemetry_enabled: settings.telemetry_enabled,
                locale: settings.locale.clone(),
                installed_agents: agent_summary.templates,
                custom_agent_count: agent_summary.custom_count,
            };
            tauri::async_runtime::spawn_blocking(move || {
                telemetry.start(start_ctx);
            });
        }

        // Desktop deep links: cold start + runtime open URLs.
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            use tauri_plugin_deep_link::DeepLinkExt;
            // Linux / Windows dev: associate schemes with the current executable.
            #[cfg(any(target_os = "linux", all(debug_assertions, windows)))]
            {
                if let Err(e) = app.deep_link().register_all() {
                    log::warn!(target: "agentero::op", "deep_link register_all failed: {e}");
                }
            }
            if let Ok(Some(urls)) = app.deep_link().get_current() {
                let list: Vec<String> = urls.into_iter().map(|u| u.to_string()).collect();
                crate::app::open_request::handle_deep_link_urls(app.handle(), &list);
            }
            // Dev / direct spawn: CLI may pass agentero://… as argv when the
            // OS scheme is not registered (common with `tauri dev`).
            let argv: Vec<String> = std::env::args().collect();
            crate::app::open_request::handle_argv_urls(app.handle(), &argv);
            // Consume a request file left by `agentero open` before we listened.
            if let Some(request) = crate::app::open_request::take_cli_open_request_file() {
                let _ = crate::app::open_request::handle_open_request(app.handle(), request);
            }
            if let Some(req) = crate::app::open_request::take_cli_ui_request_file() {
                let _ = crate::app::open_request::handle_ui_request(app.handle(), req);
            }
            crate::app::open_request::spawn_cli_open_request_watcher(app.handle().clone());
            let handle = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                let list: Vec<String> = event.urls().into_iter().map(|u| u.to_string()).collect();
                let handle = handle.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    crate::app::open_request::handle_deep_link_urls(&handle, &list);
                });
            });
        }

        // Finder "Open with Agentero" Quick Action: default-installed and kept
        // current on macOS (opt-out remembered via a config marker).
        #[cfg(target_os = "macos")]
        {
            tauri::async_runtime::spawn_blocking(|| {
                crate::app::finder_service::ensure_installed();
            });
        }

        // Auto sync: resume background schedulers for configured vaults.
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        app.state::<crate::integration::sync::SyncService>()
            .start_all(app.handle());

        setup.finish_ok();
        Ok(())
    });

    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        builder = builder.on_menu_event(|app, event| {
            let id = event.id().as_ref();
            if id == "close_tab_or_window" {
                // Cmd+W is app-global on macOS. When Settings is focused, close
                // that native window instead of forwarding the command to the
                // main renderer, where it would close the active document tab.
                if let Some(settings) =
                    app.get_window(crate::app::window::commands::SETTINGS_WINDOW_LABEL)
                {
                    if settings.is_focused().unwrap_or(false) {
                        let _ = settings.close();
                        return;
                    }
                }
            }
            if id == "new_window" {
                // `window_new` is async so webview creation never runs inside this
                // main-thread menu callback (see its doc comment).
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = crate::app::window::commands::window_new(app).await {
                        log::error!(target: "agentero::op", "op end window_new ok=false error={e}");
                    }
                });
                return;
            }
            // Remaining menu ids are renderer actions: broadcast one
            // `menu:invoked` event with the action id (naming per
            // docs/architecture.md).
            let _ = app.emit(
                crate::app::menu::MENU_INVOKED_EVENT,
                serde_json::json!({ "action": id }),
            );
        });
    }

    #[cfg(not(target_os = "ios"))]
    {
        builder = builder.on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                sidebar_browser::close_window(window.label());
                #[cfg(not(any(target_os = "ios", target_os = "android")))]
                crate::features::terminal_session::close_window_sessions(window.label());
                #[cfg(target_os = "macos")]
                menu::release_window(window.app_handle(), window.label());
                window.state::<FsWatchController>().stop(window.label());
                #[cfg(not(any(target_os = "ios", target_os = "android")))]
                window
                    .state::<crate::integration::plugins::online::OnlinePlugins>()
                    .release(window.label());
                window
                    .state::<Arc<crate::features::agent::team::TeamService>>()
                    .release_closed_window(window.label());
                window
                    .state::<Arc<crate::features::writing::review::ReviewService>>()
                    .release_closed_window(window.label());
                // The window is gone, so it must not keep pinning any vault's
                // Host resources (see `VaultHolders`). The global release
                // sequence is async; spawn it so this synchronous event
                // callback never blocks the event loop.
                let drained = window
                    .state::<vault_session::VaultHolders>()
                    .drain_window(window.label());
                #[cfg(not(any(target_os = "ios", target_os = "android")))]
                window
                    .state::<crate::integration::plugins::PluginManager>()
                    .unload(window.label(), None, None);
                if !drained.is_empty() {
                    let app = window.app_handle().clone();
                    tauri::async_runtime::spawn(async move {
                        for vault in drained {
                            vault_session::lifecycle::release_vault_resources(
                                &app,
                                std::path::Path::new(&vault),
                            )
                            .await;
                        }
                    });
                }
                if window.label() == crate::app::window::commands::SETTINGS_WINDOW_LABEL {
                    crate::app::window::commands::emit_window_closed(
                        window.app_handle(),
                        "settings",
                        None,
                    );
                }
                if let Some(view) =
                    crate::app::window::commands::feature_view_from_label(window.label())
                {
                    crate::app::window::commands::emit_window_closed(
                        window.app_handle(),
                        "feature",
                        Some(view),
                    );
                }
            }
        });
    }

    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut context = tauri::generate_context!();
    // WebKitGTK can omit dropped File objects. Keep GTK's native file-path
    // events enabled so the frontend's existing OS-drop handlers can import.
    // Unlike WebView2, GTK still forwards in-app HTML5 drags.
    #[cfg(target_os = "linux")]
    for window in &mut context.config_mut().app.windows {
        window.drag_drop_enabled = true;
    }

    // WebView2 configures its proxy as part of each environment creation.
    // Apply the same value everywhere so Agentero and ChatGPT keep one
    // persistent profile with matching environment options.
    #[cfg(windows)]
    if let Some(proxy_url) = webview_proxy {
        for window in &mut context.config_mut().app.windows {
            window.proxy_url = Some(proxy_url.clone());
        }
    }

    let build_start = run_start.elapsed();
    builder
        .build(context)
        .inspect(|_| {
            let built_at = run_start.elapsed();
            log::info!(
                target: "agentero::op",
                "boot stage=app-built duration_ms={} since_run_ms={} run_epoch_ms={} pid={}",
                (built_at - build_start).as_millis(),
                built_at.as_millis(),
                run_epoch_ms,
                std::process::id()
            );
        })
        .expect("error while building tauri application")
        .run(|app, event| {
            let _ = &app;
            #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
            if matches!(event, tauri::RunEvent::Exit) {
                app.state::<crate::features::paper::discovery::recommend::managed_embedding::ManagedEmbedding>().shutdown();
            }
            if matches!(
                event,
                tauri::RunEvent::Exit | tauri::RunEvent::ExitRequested { .. }
            ) {
                app.state::<Arc<crate::features::agent::session::pool::AgentWarmPool>>()
                    .shutdown();
                app.state::<Arc<crate::features::agent::session::query::AgentQueryPool>>()
                    .shutdown();
                #[cfg(not(any(target_os = "ios", target_os = "android")))]
                app.state::<Arc<crate::features::agent::delegate::DelegateBridge>>()
                    .shutdown();
                app.state::<Arc<crate::features::agent::team::TeamService>>()
                    .shutdown();
                #[cfg(not(target_os = "ios"))]
                app.state::<Arc<ConnectorController>>().stop();
                // The MCP HTTP listener and the ChatGPT tunnel child are both
                // desktop-only; stop them here so port 8765/8080 are released
                // when the app quits. This matches Connector/Bridge behavior.
                #[cfg(not(target_os = "ios"))]
                {
                    app.state::<Arc<McpController>>().stop_server();
                    app.state::<Arc<McpTunnelController>>().stop();
                }
                // Close the mobile relay rather than letting the socket die with
                // the process, so paired clients see a clean shutdown. `stop`
                // takes the runtime, so the second call in this arm is a no-op.
                let _ = app
                    .state::<crate::integration::bridge::BridgeController>()
                    .stop();
                #[cfg(not(any(target_os = "android", target_os = "ios")))]
                app.state::<Arc<crate::core::telemetry::Telemetry>>()
                    .shutdown();
                #[cfg(not(any(target_os = "android", target_os = "ios")))]
                app.state::<crate::features::rtex::RtexSessions>()
                    .stop_all();
                #[cfg(not(any(target_os = "ios", target_os = "android")))]
                crate::features::terminal_session::shutdown_all();
            }
            // Best-effort final push for the desktop's scheduled sync.
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            if matches!(event, tauri::RunEvent::Exit) {
                app.state::<crate::integration::sync::SyncService>()
                    .flush_on_exit(app);
            }
        });
}
