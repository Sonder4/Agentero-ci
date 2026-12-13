use super::bridge::GrantRole;
use super::models::TeamPermission;
use super::service::{TeamService, WorkerRun};
use crate::core::error::AppError;
use crate::features::agent::{
    self, AgentEventEmitter, AgentRegistry, AgentWarmPool, AskUserGate, ElicitationGate,
    PermissionGate, PermissionPolicy, RunOnceParams,
};
use std::sync::Arc;
use tauri::{AppHandle, Manager};

pub(super) async fn run(
    service: &Arc<TeamService>,
    app: &AppHandle,
    run: &WorkerRun,
) -> Result<agent::models::AgentResultPayload, AppError> {
    tokio::fs::create_dir_all(&run.cwd).await?;
    if *run.cancellation.borrow() {
        return Ok(agent::models::AgentResultPayload {
            artifacts: Vec::new(),
            session_id: run.dispatch.id.clone(),
            message_id: run.dispatch.id.clone(),
            content: String::new(),
            reasoning: None,
            sources: Vec::new(),
            stop_reason: Some("cancelled".into()),
            provider_session_id: run.provider_session_id.clone(),
            telemetry: None,
        });
    }
    let desc = app
        .state::<AgentRegistry>()
        .resolve_default(Some(&run.config.agent_id))?;
    let role = GrantRole::Worker {
        worker_id: run.worker_id.clone(),
        dispatch_id: run.dispatch.id.clone(),
    };
    let mcp_servers = match service
        .bridge
        .attach(service, app, &run.team_id, role)
        .await
    {
        Ok(server) => vec![server],
        Err(error) => {
            log::warn!(target: "agentero::agent", "team worker MCP unavailable: {error}");
            Vec::new()
        }
    };
    let prompt = format!(
        "You are an Agentero collaborator. {} The user's Vault is at `{}`: read files there \
         as reference, but never write to it. Your working folder is the current directory. \
         Provide proposed TeX changes for review instead of applying them. \
         Use send_to_lead if available, then finish your turn.\n\nTask:\n{}",
        run.config.role.instructions(),
        run.vault.display(),
        run.dispatch.prompt,
    );
    agent::run_once(RunOnceParams {
        app: AgentEventEmitter::new(app.clone(), &run.window),
        desc,
        session_id: run.dispatch.id.clone(),
        message_id: run.dispatch.id.clone(),
        prompt,
        is_acp_command: true,
        images: Vec::new(),
        workflow: None,
        target: None,
        vault_path: Some(run.cwd.to_string_lossy().into_owned()),
        working_dir: None,
        preferred_model_id: None,
        preferred_collaboration_mode_id: None,
        preferred_reasoning_effort: None,
        prefer_highest_reasoning_effort: false,
        fast_mode: None,
        skill_ids: Vec::new(),
        permission_policy: match run.config.permission {
            TeamPermission::ReadOnly => PermissionPolicy::TeamReadOnly,
            TeamPermission::Ask => PermissionPolicy::TeamAsk,
        },
        permission_gate: app.state::<PermissionGate>().inner().clone(),
        elicitation_gate: app.state::<ElicitationGate>().inner().clone(),
        ask_user_gate: app.state::<AskUserGate>().inner().clone(),
        response_language: None,
        personal_prompt: None,
        cancellation: run.cancellation.clone(),
        run_controller: None,
        remote: None,
        resume_session_id: run.provider_session_id.clone(),
        warm_pool: Some(app.state::<Arc<AgentWarmPool>>().inner().clone()),
        context: None,
        resume_transcript: None,
        delegate_mcp: mcp_servers,
        delegate_hint: None,
        suppress_transcript: false,
        permission_host: None,
        progress: None,
        user_wait: None,
    })
    .await
}
