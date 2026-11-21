use super::models::{
    TeamAction, TeamDispatch, TeamDispatchStatus, TeamReceipt, TeamReportBatch, TeamSnapshot,
    TeamWorkerConfig, TeamWorkerSnapshot,
};
use crate::core::error::AppError;
use crate::features::agent::AgentRegistry;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::watch;
use uuid::Uuid;

const MAX_RUNNING: usize = 4;

pub struct TeamService {
    state: Mutex<TeamState>,
    pub(super) bridge: super::bridge::TeamBridge,
}

#[derive(Default)]
struct TeamState {
    teams: HashMap<String, Team>,
    in_flight: usize,
    stopping: bool,
}

struct Team {
    id: String,
    vault: PathBuf,
    window: String,
    revision: u64,
    workers: Vec<Worker>,
    reports: Vec<TeamReceipt>,
    pending: VecDeque<TeamReceipt>,
    leased: Option<TeamReportBatch>,
}

struct Worker {
    metadata: WorkerMetadata,
    queue: VecDeque<String>,
    active: Option<ActiveDispatch>,
    dispatches: Vec<TeamDispatch>,
}

struct ActiveDispatch {
    id: String,
    cancel: watch::Sender<bool>,
    manual_report: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkerMetadata {
    id: String,
    config: TeamWorkerConfig,
    archived: bool,
    provider_session_id: Option<String>,
}

pub(super) struct WorkerRun {
    pub team_id: String,
    pub worker_id: String,
    pub window: String,
    pub config: TeamWorkerConfig,
    pub dispatch: TeamDispatch,
    pub vault: PathBuf,
    pub cwd: PathBuf,
    pub provider_session_id: Option<String>,
    pub cancellation: watch::Receiver<bool>,
}

impl TeamService {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(TeamState::default()),
            bridge: super::bridge::TeamBridge::default(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, TeamState> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub fn open(&self, window: &str, vault: &str, team_id: &str) -> Result<TeamSnapshot, AppError> {
        let id = Uuid::parse_str(team_id)
            .map_err(|_| AppError::message("invalid team id"))?
            .to_string();
        let vault = crate::features::open_request::validate_open_dir(Path::new(vault))?;
        let mut state = self.lock();
        if state.stopping {
            return Err(AppError::message("collaboration is shutting down"));
        }
        if let Some(team) = state.teams.get(&id) {
            if team.window != window || team.vault != vault {
                return Err(AppError::message("team belongs to another Vault or window"));
            }
            return Ok(team.snapshot());
        }
        let metadata = team_settings(&vault, &id);
        let workers = match std::fs::read(&metadata) {
            Ok(raw) => serde_json::from_slice::<Vec<WorkerMetadata>>(&raw)
                .map_err(|error| AppError::message(error.to_string()))?
                .into_iter()
                .map(Worker::new)
                .collect(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error.into()),
        };
        let team = Team {
            id: id.clone(),
            vault,
            window: window.into(),
            revision: 0,
            workers,
            reports: Vec::new(),
            pending: VecDeque::new(),
            leased: None,
        };
        let snapshot = team.snapshot();
        state.teams.insert(id, team);
        Ok(snapshot)
    }

    pub fn snapshot(&self, id: &str, window: &str) -> Result<TeamSnapshot, AppError> {
        Ok(self.lock().team(id, window)?.snapshot())
    }

    pub fn action(
        self: &Arc<Self>,
        app: &AppHandle,
        id: &str,
        window: &str,
        action: TeamAction,
    ) -> Result<TeamSnapshot, AppError> {
        let snapshot = {
            let mut state = self.lock();
            let team = state.team_mut(id, window)?;
            match action {
                TeamAction::Create { mut config, prompt } => {
                    // An empty id (Lead MCP without a choice) uses the default agent.
                    let preferred = Some(config.agent_id.trim()).filter(|id| !id.is_empty());
                    let agent = app.state::<AgentRegistry>().resolve_default(preferred)?;
                    if crate::features::agent::models::is_builtin_template(&agent.template) {
                        return Err(AppError::message("collaborators need an ACP agent"));
                    }
                    config.agent_id = agent.id;
                    let mut worker = Worker::new(WorkerMetadata {
                        id: Uuid::new_v4().to_string(),
                        config,
                        archived: false,
                        provider_session_id: None,
                    });
                    if let Some(prompt) = prompt.filter(|text| !text.trim().is_empty()) {
                        worker.enqueue(prompt, false)?;
                    }
                    team.workers.push(worker);
                    if let Err(error) = team.save() {
                        team.workers.pop();
                        return Err(error);
                    }
                }
                TeamAction::Send {
                    worker_id,
                    prompt,
                    steer,
                } => {
                    team.worker_mut(&worker_id)?.enqueue(prompt, steer)?;
                }
                TeamAction::CancelQueued {
                    worker_id,
                    dispatch_id,
                } => {
                    let worker = team.worker_mut(&worker_id)?;
                    let index = worker
                        .queue
                        .iter()
                        .position(|queued| queued == &dispatch_id)
                        .ok_or_else(|| AppError::message("dispatch is no longer queued"))?;
                    worker.queue.remove(index);
                    worker.set_status(&dispatch_id, TeamDispatchStatus::Cancelled);
                }
                TeamAction::Interrupt { worker_id } => {
                    let worker = team.worker_mut(&worker_id)?;
                    let active = worker
                        .active
                        .as_ref()
                        .ok_or_else(|| AppError::message("collaborator is idle"))?;
                    active.cancel.send_replace(true);
                }
                TeamAction::Archive { worker_id } => {
                    let worker = team.worker_mut(&worker_id)?;
                    worker.metadata.archived = true;
                    if let Err(error) = team.save() {
                        team.worker_mut(&worker_id)?.metadata.archived = false;
                        return Err(error);
                    }
                    team.worker_mut(&worker_id)?.cancel_all();
                }
            }
            team.changed()
        };
        publish(app, window, &snapshot);
        self.schedule(app);
        Ok(snapshot)
    }

    pub fn claim_reports(
        &self,
        id: &str,
        window: &str,
    ) -> Result<Option<TeamReportBatch>, AppError> {
        let mut state = self.lock();
        let team = state.team_mut(id, window)?;
        if team.pending.is_empty() || team.leased.is_some() {
            return Ok(None);
        }
        let batch = TeamReportBatch {
            id: Uuid::new_v4().to_string(),
            reports: team.pending.drain(..).collect(),
        };
        team.leased = Some(batch.clone());
        Ok(Some(batch))
    }

    pub fn finish_reports(
        &self,
        app: &AppHandle,
        id: &str,
        window: &str,
        batch_id: &str,
        accepted: bool,
    ) -> Result<(), AppError> {
        let mut state = self.lock();
        let team = state.team_mut(id, window)?;
        let Some(batch) = team.leased.take_if(|batch| batch.id == batch_id) else {
            return Err(AppError::message("the report batch is no longer pending"));
        };
        if !accepted {
            for report in batch.reports.into_iter().rev() {
                team.pending.push_front(report);
            }
            return Ok(());
        }
        let snapshot = team.changed();
        drop(state);
        publish(app, window, &snapshot);
        Ok(())
    }

    pub(super) fn worker_report(
        &self,
        team_id: &str,
        worker_id: &str,
        run_id: &str,
        message: String,
    ) -> Result<(), AppError> {
        let mut state = self.lock();
        let team = state
            .teams
            .get_mut(team_id)
            .ok_or_else(|| AppError::message("team closed"))?;
        let worker = team.worker_mut(worker_id)?;
        let active = worker
            .active
            .as_mut()
            .filter(|active| active.id == run_id)
            .ok_or_else(|| AppError::message("worker turn is no longer active"))?;
        active.manual_report = Some(message);
        Ok(())
    }

    pub(super) fn complete_run(
        self: &Arc<Self>,
        app: &AppHandle,
        run: WorkerRun,
        result: Result<crate::features::agent::models::AgentResultPayload, AppError>,
    ) {
        self.bridge
            .revoke_worker(&run.team_id, &run.worker_id, &run.dispatch.id);
        let snapshot = {
            let mut state = self.lock();
            state.in_flight = state.in_flight.saturating_sub(1);
            state.teams.get_mut(&run.team_id).and_then(|team| {
                let worker = team.worker_mut(&run.worker_id).ok()?;
                let active = worker
                    .active
                    .take_if(|active| active.id == run.dispatch.id)?;
                let (status, text, provider) = match result {
                    Ok(payload) if payload.stop_reason.as_deref() == Some("cancelled") => (
                        TeamDispatchStatus::Cancelled,
                        payload.content,
                        payload.provider_session_id,
                    ),
                    Ok(payload) => (
                        TeamDispatchStatus::Completed,
                        payload.content,
                        payload.provider_session_id,
                    ),
                    Err(error) => (TeamDispatchStatus::Failed, error.to_string(), None),
                };
                worker.set_status(&run.dispatch.id, status);
                if provider.is_some() {
                    worker.metadata.provider_session_id = provider;
                }
                let archived = worker.metadata.archived;
                if !archived {
                    let report = TeamReceipt {
                        id: Uuid::new_v4().to_string(),
                        worker_id: run.worker_id,
                        dispatch_id: run.dispatch.id,
                        text: active.manual_report.unwrap_or(text),
                        status,
                    };
                    team.pending.push_back(report.clone());
                    team.reports.push(report);
                }
                if let Err(error) = team.save() {
                    log::warn!(target: "agentero::agent", "team metadata save failed: {error}");
                }
                Some((team.window.clone(), team.changed()))
            })
        };
        if let Some((window, snapshot)) = snapshot {
            publish(app, &window, &snapshot);
        }
        self.schedule(app);
    }

    fn schedule(self: &Arc<Self>, app: &AppHandle) {
        let (runs, updates) = self.lock().claim_runs();
        for (window, snapshot) in updates {
            publish(app, &window, &snapshot);
        }
        for run in runs {
            let service = self.clone();
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let result = super::worker::run(&service, &app, &run).await;
                service.complete_run(&app, run, result);
            });
        }
    }

    pub fn release_closed_window(&self, window: &str) {
        self.release_teams(|team| team.window == window);
    }

    pub fn release_window(&self, vault: &Path, window: &str) {
        // Teams store the path from `validate_open_dir`; the release key is a
        // plain canonical path, which keeps the `\\?\` prefix on Windows.
        let vault = crate::features::open_request::validate_open_dir(vault)
            .unwrap_or_else(|_| vault.to_path_buf());
        self.release_teams(|team| team.vault == vault && team.window == window);
    }

    fn release_teams(&self, release: impl Fn(&Team) -> bool) {
        let mut state = self.lock();
        state.teams.retain(|id, team| {
            if !release(team) {
                return true;
            }
            for worker in &mut team.workers {
                worker.cancel_all();
            }
            self.bridge.revoke_team(id);
            false
        });
    }

    pub async fn attach_lead(
        self: &Arc<Self>,
        app: &AppHandle,
        team_id: &str,
        window: &str,
        runtime_id: &str,
        vault: Option<&str>,
    ) -> Result<agent_client_protocol::v1::schema::McpServer, AppError> {
        let vault = vault.ok_or_else(|| AppError::message("collaboration needs a local Vault"))?;
        self.open(window, vault, team_id)?;
        let role = super::bridge::GrantRole::Lead {
            window: window.into(),
            run_id: runtime_id.into(),
        };
        let server = self.bridge.attach(self, app, team_id, role).await?;
        if self.lock().team(team_id, window).is_err() {
            self.finish_lead(team_id, runtime_id);
            return Err(AppError::message("the collaboration team has closed"));
        }
        Ok(server)
    }

    pub fn finish_lead(&self, team_id: &str, runtime_id: &str) {
        self.bridge.revoke_lead(team_id, runtime_id);
    }

    pub fn shutdown(&self) {
        let mut state = self.lock();
        state.stopping = true;
        for (id, team) in &mut state.teams {
            for worker in &mut team.workers {
                worker.cancel_all();
            }
            self.bridge.revoke_team(id);
        }
        self.bridge.stop();
    }
}

impl TeamState {
    fn team(&self, id: &str, window: &str) -> Result<&Team, AppError> {
        self.teams
            .get(id)
            .filter(|team| team.window == window)
            .ok_or_else(|| AppError::message("team does not belong to this window"))
    }
    fn team_mut(&mut self, id: &str, window: &str) -> Result<&mut Team, AppError> {
        self.teams
            .get_mut(id)
            .filter(|team| team.window == window)
            .ok_or_else(|| AppError::message("team does not belong to this window"))
    }
    fn claim_runs(&mut self) -> (Vec<WorkerRun>, Vec<(String, TeamSnapshot)>) {
        if self.stopping {
            return (Vec::new(), Vec::new());
        }
        let mut remaining = MAX_RUNNING.saturating_sub(self.in_flight);
        let mut runs = Vec::new();
        let mut updates = Vec::new();
        for team in self.teams.values_mut() {
            let initial = remaining;
            for worker in &mut team.workers {
                if remaining == 0 {
                    break;
                }
                if worker.active.is_some() || worker.metadata.archived {
                    continue;
                }
                let Some(id) = worker.queue.pop_front() else {
                    continue;
                };
                let Some(dispatch) = worker
                    .dispatches
                    .iter_mut()
                    .find(|dispatch| dispatch.id == id)
                else {
                    continue;
                };
                dispatch.status = TeamDispatchStatus::Running;
                let (cancel, cancellation) = watch::channel(false);
                worker.active = Some(ActiveDispatch {
                    id,
                    cancel,
                    manual_report: None,
                });
                let cwd = team_root(&team.vault)
                    .join("work")
                    .join(&team.id)
                    .join(&worker.metadata.id);
                runs.push(WorkerRun {
                    team_id: team.id.clone(),
                    worker_id: worker.metadata.id.clone(),
                    window: team.window.clone(),
                    config: worker.metadata.config.clone(),
                    dispatch: dispatch.clone(),
                    vault: team.vault.clone(),
                    cwd,
                    provider_session_id: worker.metadata.provider_session_id.clone(),
                    cancellation,
                });
                remaining -= 1;
            }
            if remaining != initial {
                updates.push((team.window.clone(), team.changed()));
            }
            if remaining == 0 {
                break;
            }
        }
        self.in_flight += runs.len();
        (runs, updates)
    }
}

impl Team {
    fn worker_mut(&mut self, id: &str) -> Result<&mut Worker, AppError> {
        self.workers
            .iter_mut()
            .find(|worker| worker.metadata.id == id)
            .ok_or_else(|| AppError::message("collaborator not found"))
    }
    fn save(&self) -> Result<(), AppError> {
        let workers: Vec<_> = self.workers.iter().map(|worker| &worker.metadata).collect();
        let file = team_settings(&self.vault, &self.id);
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let bytes = serde_json::to_vec_pretty(&workers)
            .map_err(|error| AppError::message(error.to_string()))?;
        crate::core::fs::atomic_write_with(
            &file,
            &bytes,
            &crate::core::fs::AtomicOpts::OWNER_ONLY,
        )?;
        Ok(())
    }
    fn snapshot(&self) -> TeamSnapshot {
        TeamSnapshot {
            id: self.id.clone(),
            revision: self.revision,
            workers: self.workers.iter().map(Worker::snapshot).collect(),
            reports: self.reports.clone(),
            awaiting_delivery: !self.pending.is_empty() && self.leased.is_none(),
        }
    }
    fn changed(&mut self) -> TeamSnapshot {
        self.revision += 1;
        self.snapshot()
    }
}

impl Worker {
    fn new(metadata: WorkerMetadata) -> Self {
        Self {
            metadata,
            queue: VecDeque::new(),
            active: None,
            dispatches: Vec::new(),
        }
    }
    fn enqueue(&mut self, text: String, steer: bool) -> Result<(), AppError> {
        let prompt = text.trim().to_string();
        if self.metadata.archived || prompt.is_empty() {
            return Err(AppError::message(
                "collaborator is archived or task is empty",
            ));
        }
        let id = Uuid::new_v4().to_string();
        if steer {
            self.queue.push_front(id.clone());
        } else {
            self.queue.push_back(id.clone());
        }
        self.dispatches.push(TeamDispatch {
            id,
            prompt,
            status: TeamDispatchStatus::Queued,
        });
        Ok(())
    }
    fn set_status(&mut self, id: &str, status: TeamDispatchStatus) {
        if let Some(dispatch) = self.dispatches.iter_mut().find(|item| item.id == id) {
            dispatch.status = status;
        }
    }
    fn cancel_all(&mut self) {
        if let Some(active) = &self.active {
            active.cancel.send_replace(true);
        }
        while let Some(id) = self.queue.pop_front() {
            self.set_status(&id, TeamDispatchStatus::Cancelled);
        }
    }
    fn snapshot(&self) -> TeamWorkerSnapshot {
        TeamWorkerSnapshot {
            id: self.metadata.id.clone(),
            config: self.metadata.config.clone(),
            archived: self.metadata.archived,
            provider_session_id: self.metadata.provider_session_id.clone(),
            dispatches: self.dispatches.clone(),
        }
    }
}

fn team_root(vault: &Path) -> PathBuf {
    let hash = Sha256::digest(vault.to_string_lossy().as_bytes());
    crate::core::paths::agentero_config_dir()
        .join("agent-teams")
        .join(hex::encode(hash))
}

fn team_settings(vault: &Path, id: &str) -> PathBuf {
    team_root(vault).join(format!("{id}.json"))
}

fn publish(app: &AppHandle, window: &str, snapshot: &TeamSnapshot) {
    let _ = app.emit_to(
        tauri::EventTarget::webview_window(window),
        "agent:team-changed",
        snapshot,
    );
}
