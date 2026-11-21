use crate::features::agent::team::bridge::{self, TeamGrant, TeamTool, WORKER_ARG};
use crate::features::agent::team::models::{
    TeamAction, TeamPermission, TeamRole, TeamWorkerConfig,
};
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::{Implementation, ServerCapabilities, ServerConfig};
use rmcp::{tool, tool_handler, tool_router, ServerHandler, ServiceExt};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use std::path::Path;

#[derive(Clone)]
struct LeadMcp {
    grant: TeamGrant,
    #[allow(dead_code)]
    tool_router: rmcp::handler::server::router::tool::ToolRouter<Self>,
}

#[derive(Clone)]
struct WorkerMcp {
    grant: TeamGrant,
    #[allow(dead_code)]
    tool_router: rmcp::handler::server::router::tool::ToolRouter<Self>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct CreateWorkerArgs {
    /// One of literature, analysis, writing, reviewer, typesetting.
    role: TeamRole,
    /// An id from `list_workers().agents`; omit to use the default agent.
    #[serde(default)]
    agent_id: Option<String>,
    /// readOnly (default) or ask.
    #[serde(default)]
    permission: TeamPermission,
    /// The first task for the collaborator.
    #[serde(default)]
    prompt: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct SendArgs {
    worker_id: String,
    prompt: String,
    #[serde(default)]
    steer: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct WorkerArgs {
    worker_id: String,
}

#[derive(Deserialize, JsonSchema)]
struct ReportArgs {
    message: String,
}

#[tool_router]
impl LeadMcp {
    async fn action(&self, action: TeamAction) -> Result<Json<Value>, String> {
        bridge::call(&self.grant, TeamTool::Action { action })
            .await
            .map(Json)
    }

    #[tool(
        description = "Create a collaborator in this conversation, optionally with the first task."
    )]
    async fn create_worker(
        &self,
        Parameters(args): Parameters<CreateWorkerArgs>,
    ) -> Result<Json<Value>, String> {
        self.action(TeamAction::Create {
            config: TeamWorkerConfig {
                role: args.role,
                agent_id: args.agent_id.unwrap_or_default(),
                permission: args.permission,
            },
            prompt: args.prompt,
        })
        .await
    }

    #[tool(
        description = "Dispatch a task. Worker queues are FIFO; steer prioritizes the next turn."
    )]
    async fn send_to_worker(
        &self,
        Parameters(args): Parameters<SendArgs>,
    ) -> Result<Json<Value>, String> {
        self.action(TeamAction::Send {
            worker_id: args.worker_id,
            prompt: args.prompt,
            steer: args.steer,
        })
        .await
    }

    #[tool(
        description = "List this conversation's collaborators with their dispatch status, and the agents a new collaborator can use."
    )]
    async fn list_workers(&self) -> Result<Json<Value>, String> {
        bridge::call(&self.grant, TeamTool::ListWorkers)
            .await
            .map(Json)
    }

    #[tool(description = "Read one collaborator's state and queue.")]
    async fn get_worker_status(
        &self,
        Parameters(args): Parameters<WorkerArgs>,
    ) -> Result<Json<Value>, String> {
        bridge::call(
            &self.grant,
            TeamTool::WorkerStatus {
                worker_id: args.worker_id,
            },
        )
        .await
        .map(Json)
    }

    #[tool(
        description = "Request cancellation of the collaborator's running turn. Queued turns remain."
    )]
    async fn interrupt_worker(
        &self,
        Parameters(args): Parameters<WorkerArgs>,
    ) -> Result<Json<Value>, String> {
        self.action(TeamAction::Interrupt {
            worker_id: args.worker_id,
        })
        .await
    }

    #[tool(description = "Archive this collaborator and cancel its running and queued tasks.")]
    async fn archive_worker(
        &self,
        Parameters(args): Parameters<WorkerArgs>,
    ) -> Result<Json<Value>, String> {
        self.action(TeamAction::Archive {
            worker_id: args.worker_id,
        })
        .await
    }
}

#[tool_router]
impl WorkerMcp {
    #[tool(
        description = "Submit the result for this turn to the Lead. The Host delivers it when the turn ends."
    )]
    async fn send_to_lead(
        &self,
        Parameters(args): Parameters<ReportArgs>,
    ) -> Result<Json<Value>, String> {
        bridge::call(
            &self.grant,
            TeamTool::SendToLead {
                message: args.message,
            },
        )
        .await
        .map(Json)
    }
}

fn server_info(instructions: &str) -> ServerConfig {
    ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
        .with_instructions(instructions)
        .with_server_info(Implementation::new(
            "agentero-team",
            env!("CARGO_PKG_VERSION"),
        ))
}

#[tool_handler]
impl ServerHandler for LeadMcp {
    fn get_info(&self) -> ServerConfig {
        server_info("Manage collaborators in the current Agentero conversation.")
    }
}

#[tool_handler]
impl ServerHandler for WorkerMcp {
    fn get_info(&self) -> ServerConfig {
        server_info("Report your result to the Lead of the current Agentero collaboration.")
    }
}

pub fn try_run_team_mcp() -> Option<i32> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some(WORKER_ARG) {
        return None;
    }
    let Some(path) = args.next() else {
        return Some(2);
    };
    if args.next().is_some() {
        return Some(2);
    }
    Some(match serve(Path::new(&path)) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("agentero-team: {error}");
            1
        }
    })
}

fn serve(path: &Path) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    let grant: TeamGrant = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    runtime.block_on(async move {
        if grant.is_lead {
            LeadMcp {
                grant,
                tool_router: LeadMcp::tool_router(),
            }
            .serve(rmcp::transport::stdio())
            .await
            .map_err(|error| error.to_string())?
            .waiting()
            .await
            .map_err(|error| error.to_string())?;
        } else {
            WorkerMcp {
                grant,
                tool_router: WorkerMcp::tool_router(),
            }
            .serve(rmcp::transport::stdio())
            .await
            .map_err(|error| error.to_string())?
            .waiting()
            .await
            .map_err(|error| error.to_string())?;
        }
        Ok(())
    })
}
