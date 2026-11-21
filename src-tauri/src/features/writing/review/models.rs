use serde::{Deserialize, Serialize};

/// The author's decision on one hunk. Decisions belong to one round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ReviewDecision {
    #[default]
    Pending,
    Accepted,
    Rejected,
}

/// One changed line range of the reviewed TeX file, base copy versus work copy.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ReviewHunk {
    /// Valid only inside its round.
    pub id: String,
    /// 1-based line in the base text where the change starts.
    pub before_start: u32,
    pub before: String,
    /// 1-based first line in the work copy.
    pub after_start: u32,
    pub after: String,
    pub decision: ReviewDecision,
}

/// State of one review task as the window sees it.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ReviewSnapshot {
    pub task_id: String,
    /// Increases on every change; a reader keeps the highest it has seen.
    pub seq: u32,
    /// Increases whenever the work copy's text changes; hunk ids reset with it.
    pub round: u32,
    /// The project's root file in the Vault.
    pub root_path: String,
    /// The single TeX file this review can write back to.
    pub target_path: String,
    /// The work copy the Agent edits (project directory).
    pub work_dir: String,
    /// Hash of the target text the hunks were computed against.
    pub base_revision: String,
    pub hunks: Vec<ReviewHunk>,
}
