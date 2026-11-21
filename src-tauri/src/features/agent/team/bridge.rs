use super::models::TeamAction;
use super::service::TeamService;
use crate::core::error::AppError;
use agent_client_protocol::v1::schema::{McpServer, McpServerStdio};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tauri::AppHandle;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::OnceCell;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub(crate) const WORKER_ARG: &str = "--agentero-team-mcp";
const FRAME_LIMIT: usize = 1_048_576;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TeamGrant {
    pub port: u16,
    pub token: String,
    pub is_lead: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum TeamTool {
    Action { action: TeamAction },
    ListWorkers,
    WorkerStatus { worker_id: String },
    SendToLead { message: String },
}

#[derive(Serialize, Deserialize)]
struct WireRequest {
    token: String,
    tool: TeamTool,
}

#[derive(Clone)]
pub(crate) enum GrantRole {
    Lead {
        window: String,
        run_id: String,
    },
    Worker {
        worker_id: String,
        dispatch_id: String,
    },
}

#[derive(Clone)]
struct Capability {
    team_id: String,
    role: GrantRole,
    file: PathBuf,
}

#[derive(Default)]
pub(super) struct TeamBridge {
    port: OnceCell<u16>,
    capabilities: Mutex<HashMap<String, Capability>>,
    cancel: CancellationToken,
}

impl TeamBridge {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Capability>> {
        self.capabilities
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    pub(super) async fn attach(
        &self,
        service: &Arc<TeamService>,
        app: &AppHandle,
        id: &str,
        role: GrantRole,
    ) -> Result<McpServer, AppError> {
        let port = self
            .port
            .get_or_try_init(|| async {
                let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
                let port = listener.local_addr()?.port();
                let service = service.clone();
                let app = app.clone();
                let cancel = self.cancel.clone();
                tauri::async_runtime::spawn(async move {
                    serve(listener, service, app, cancel).await;
                });
                Ok::<_, std::io::Error>(port)
            })
            .await?;

        let token = Uuid::new_v4().to_string();
        let file = crate::core::paths::agentero_config_dir()
            .join("team-grants")
            .join(format!("{token}.json"));
        let grant = TeamGrant {
            port: *port,
            token: token.clone(),
            is_lead: matches!(role, GrantRole::Lead { .. }),
        };
        let bytes =
            serde_json::to_vec(&grant).map_err(|error| AppError::message(error.to_string()))?;
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        crate::core::fs::atomic_write_with(
            &file,
            &bytes,
            &crate::core::fs::AtomicOpts::OWNER_ONLY,
        )?;
        let capability = Capability {
            team_id: id.into(),
            role,
            file: file.clone(),
        };
        self.lock().insert(token, capability);
        let stdio = McpServerStdio::new("agentero-team", std::env::current_exe()?)
            .args(vec![WORKER_ARG.into(), file.to_string_lossy().into_owned()]);
        Ok(McpServer::Stdio(stdio))
    }

    pub(super) fn revoke_lead(&self, id: &str, run_id: &str) {
        self.revoke(|cap| {
            cap.team_id == id
                && matches!(&cap.role, GrantRole::Lead { run_id: run, .. } if run == run_id)
        });
    }

    pub(super) fn revoke_worker(&self, id: &str, worker: &str, dispatch: &str) {
        self.revoke(|cap| cap.team_id == id && matches!(&cap.role, GrantRole::Worker { worker_id, dispatch_id } if worker_id == worker && dispatch_id == dispatch));
    }

    pub(super) fn revoke_team(&self, id: &str) {
        self.revoke(|cap| cap.team_id == id);
    }

    fn revoke(&self, matches: impl Fn(&Capability) -> bool) {
        self.lock().retain(|_, cap| {
            if !matches(cap) {
                return true;
            }
            let _ = std::fs::remove_file(&cap.file);
            false
        });
    }

    pub(super) fn stop(&self) {
        self.cancel.cancel();
        self.revoke(|_| true);
    }
}

async fn serve(
    listener: TcpListener,
    service: Arc<TeamService>,
    app: AppHandle,
    cancel: CancellationToken,
) {
    loop {
        let result = tokio::select! {
            result = listener.accept() => result,
            _ = cancel.cancelled() => return,
        };
        let Ok((mut stream, _)) = result else {
            return;
        };
        let service = service.clone();
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let _ = tokio::time::timeout(Duration::from_secs(6), async {
                let request = read_frame::<WireRequest>(&mut stream).await?;
                let response = dispatch(&service, &app, request);
                write_frame(&mut stream, &response).await
            })
            .await;
        });
    }
}

fn dispatch(
    service: &Arc<TeamService>,
    app: &AppHandle,
    request: WireRequest,
) -> Result<Value, String> {
    let cap = service
        .bridge
        .lock()
        .get(&request.token)
        .cloned()
        .ok_or_else(|| "unknown or expired team grant".to_string())?;
    let failed = |error: AppError| error.to_string();
    match (cap.role, request.tool) {
        (GrantRole::Lead { window, .. }, TeamTool::Action { action }) => {
            let state = service
                .action(app, &cap.team_id, &window, action)
                .map_err(failed)?;
            Ok(json!({ "teamId": state.id, "workers": state.workers }))
        }
        (GrantRole::Lead { window, .. }, TeamTool::ListWorkers) => {
            let state = service.snapshot(&cap.team_id, &window).map_err(failed)?;
            Ok(json!({
                "teamId": state.id,
                "workers": state.workers,
                "agents": available_agents(app),
            }))
        }
        (GrantRole::Lead { window, .. }, TeamTool::WorkerStatus { worker_id }) => {
            let state = service.snapshot(&cap.team_id, &window).map_err(failed)?;
            let worker = state
                .workers
                .into_iter()
                .find(|worker| worker.id == worker_id)
                .ok_or_else(|| "collaborator not found".to_string())?;
            Ok(json!(worker))
        }
        (
            GrantRole::Worker {
                worker_id,
                dispatch_id,
            },
            TeamTool::SendToLead { message },
        ) => {
            if message.trim().is_empty() {
                return Err("report is empty".into());
            }
            service
                .worker_report(&cap.team_id, &worker_id, &dispatch_id, message)
                .map_err(failed)?;
            Ok(json!({"workerId": worker_id, "status": "queued"}))
        }
        _ => Err("this team role cannot use the requested tool".into()),
    }
}

/// Local ACP agents a collaborator can run on (built-in templates excluded).
fn available_agents(app: &AppHandle) -> Vec<Value> {
    use tauri::Manager;
    let registry = app.state::<crate::features::agent::AgentRegistry>();
    let Ok(state) = registry.snapshot() else {
        return Vec::new();
    };
    state
        .agents
        .into_iter()
        .filter(|agent| {
            agent.available && !crate::features::agent::models::is_builtin_template(&agent.template)
        })
        .map(|agent| json!({ "id": agent.id, "name": agent.name }))
        .collect()
}

pub(crate) async fn call(grant: &TeamGrant, tool: TeamTool) -> Result<Value, String> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, grant.port))
        .await
        .map_err(|error| error.to_string())?;
    write_frame(
        &mut stream,
        &WireRequest {
            token: grant.token.clone(),
            tool,
        },
    )
    .await?;
    read_frame::<Result<Value, String>>(&mut stream).await?
}

async fn read_frame<T: DeserializeOwned>(stream: &mut TcpStream) -> Result<T, String> {
    let length = stream.read_u32().await.map_err(|error| error.to_string())? as usize;
    if length > FRAME_LIMIT {
        return Err("collaboration frame exceeds the size limit".into());
    }
    let mut bytes = vec![0; length];
    stream
        .read_exact(&mut bytes)
        .await
        .map_err(|error| error.to_string())?;
    serde_json::from_slice(&bytes).map_err(|error| error.to_string())
}

async fn write_frame(stream: &mut TcpStream, data: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec(data).map_err(|error| error.to_string())?;
    if bytes.len() > FRAME_LIMIT {
        return Err("collaboration frame exceeds the size limit".into());
    }
    stream
        .write_u32(bytes.len() as u32)
        .await
        .map_err(|error| error.to_string())?;
    stream
        .write_all(&bytes)
        .await
        .map_err(|error| error.to_string())
}
