//! Desktop [`agentero_mcp::McpHost`]: settings, import follow-up, live wiki
//! index, and job cancellation. The shared tool surface calls these hooks
//! and does not name Tauri itself.

use agentero_mcp::{ImportContext, McpController, McpHost, McpStatus, MCP_STATUS_EVENT};
use std::path::Path;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};

struct DesktopMcpHost {
    app: AppHandle,
    last_url: Mutex<Option<String>>,
}

#[async_trait::async_trait]
impl McpHost for DesktopMcpHost {
    fn expose_paper_text(&self) -> bool {
        self.app
            .try_state::<crate::features::system::settings::AppSettingsStore>()
            .and_then(|store| store.get().ok())
            .is_some_and(|got| got.settings.mcp_expose_paper_text)
    }

    fn import_context(&self) -> ImportContext {
        let caps = self
            .app
            .try_state::<crate::features::paper::catalog::CapsCache>()
            .map(|state| state.inner().clone());
        ImportContext {
            app: Some(crate::features::host_hooks::wrap(&self.app)),
            caps,
        }
    }

    fn after_import(
        &self,
        vault: &Path,
        plan: &agentero_core::features::paper::import::PreparationPlan,
    ) {
        crate::features::host_hooks::enqueue_preparation_plan(&self.app, vault, plan);
    }

    fn open_wiki_index(
        &self,
    ) -> Option<Arc<Mutex<agentero_core::features::vault::rename::WikiIndex>>> {
        self.app
            .try_state::<crate::features::markdown::wiki::WikiIndexState>()
            .map(|state| state.handle())
    }

    async fn after_delete(&self, vault: &Path, rels: &[String]) {
        let Some(center) = self.app.try_state::<crate::features::jobs::JobCenter>() else {
            return;
        };
        for rel in rels {
            for snapshot in center.cancel_for_paper(vault, rel).await {
                crate::features::jobs::emit_job_changed(&self.app, snapshot);
            }
        }
        center.drain_and_spawn(&self.app).await;
    }

    fn on_status(&self, status: &McpStatus) {
        let _ = self.app.emit(MCP_STATUS_EVENT, status);
        if let Ok(mut last_url) = self.last_url.lock() {
            if *last_url != status.url {
                last_url.clone_from(&status.url);
                let app = self.app.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    if let Err(error) = super::managed::sync_open(&app) {
                        log::warn!("managed MCP loopback sync: {error}");
                    }
                });
            }
        }
    }
}

pub fn attach_app(ctrl: &McpController, app: AppHandle) {
    ctrl.set_host(Arc::new(DesktopMcpHost {
        app,
        last_url: Mutex::new(None),
    }));
}
