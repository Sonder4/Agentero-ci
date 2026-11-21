use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum TeamRole {
    Literature,
    Analysis,
    Writing,
    Reviewer,
    Typesetting,
}

impl TeamRole {
    pub(crate) fn instructions(self) -> &'static str {
        match self {
            Self::Literature => "Find relevant research and cite verifiable sources.",
            Self::Analysis => "Read closely and relate each conclusion to its evidence.",
            Self::Writing => "Draft prose and suggest edits for review.",
            Self::Reviewer => "Review claims, methods, and evidence; recommend concrete fixes.",
            Self::Typesetting => "Review LaTeX and the typeset output; propose changes for review.",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum TeamPermission {
    #[default]
    ReadOnly,
    Ask,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TeamWorkerConfig {
    pub role: TeamRole,
    pub agent_id: String,
    pub permission: TeamPermission,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TeamDispatch {
    pub id: String,
    pub prompt: String,
    pub status: TeamDispatchStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum TeamDispatchStatus {
    Queued,
    Running,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TeamWorkerSnapshot {
    pub id: String,
    pub config: TeamWorkerConfig,
    pub archived: bool,
    pub provider_session_id: Option<String>,
    pub dispatches: Vec<TeamDispatch>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TeamReceipt {
    pub id: String,
    pub worker_id: String,
    pub dispatch_id: String,
    pub text: String,
    pub status: TeamDispatchStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TeamSnapshot {
    pub id: String,
    pub revision: u64,
    pub workers: Vec<TeamWorkerSnapshot>,
    pub reports: Vec<TeamReceipt>,
    pub awaiting_delivery: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TeamReportBatch {
    pub id: String,
    pub reports: Vec<TeamReceipt>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TeamAction {
    Create {
        config: TeamWorkerConfig,
        prompt: Option<String>,
    },
    Send {
        worker_id: String,
        prompt: String,
        steer: bool,
    },
    CancelQueued {
        worker_id: String,
        dispatch_id: String,
    },
    Interrupt {
        worker_id: String,
    },
    Archive {
        worker_id: String,
    },
}
