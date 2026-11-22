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

/// One changed line range of a project text file, base copy versus work copy.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ReviewHunk {
    /// Valid only inside its round.
    pub id: String,
    /// Project-relative path with forward slashes.
    pub path: String,
    /// The work copy added this file; applying creates it in the Vault.
    pub created: bool,
    /// Title of the nearest sectioning command above the change in the work
    /// copy (`\section`, `\subsection`, ...), if any.
    pub section: Option<String>,
    /// 1-based line in the base text where the change starts.
    pub before_start: u32,
    pub before: String,
    /// 1-based line in the work copy where the change starts.
    pub after_start: u32,
    pub after: String,
    pub decision: ReviewDecision,
}

/// State of one review task as its window sees it.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ReviewSnapshot {
    pub task_id: String,
    /// Increases on every change; a reader keeps the highest it has seen.
    pub seq: u32,
    /// Increases whenever the work copy's text changes; hunk ids reset with it.
    pub round: u32,
    /// Agent turns that finished in the work copy.
    pub turns: u32,
    /// The project folder in the Vault.
    pub project_dir: String,
    /// The project's root file in the Vault.
    pub root_path: String,
    /// The file the review was started from, in the Vault.
    pub source_path: String,
    /// Root file inside the unchanged base copy.
    pub base_root: String,
    /// Root file inside the work copy the Agent edits.
    pub work_root: String,
    /// The work copy folder (the Agent's working directory).
    pub work_dir: String,
    /// Changes with the base text; apply refuses an older value.
    pub base_revision: String,
    pub hunks: Vec<ReviewHunk>,
}
