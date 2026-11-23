//! Interactive ACP gates: permission, elicitation, and Grok ask-user.
//!
//! In `ask` mode the Host does not auto-decide ACP permission requests. Instead
//! it forwards the request to the frontend (`agent:permission-request`), awaits
//! the user's choice via `agent_respond_permission`, and only then replies to the
//! agent. A timeout falls back to cancelling the request.
//!
//! Codex Plan-mode `request_user_input` is bridged by codex-acp as form
//! elicitation. The Host must advertise `clientCapabilities.elicitation.form`
//! and answer `elicitation/create` or the adapter returns empty answers.

use crate::features::agent::models::ElicitationFieldValue;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;

/// Frontend → Host answer for a pending permission request.
/// `Some(option_id)` selects that option; `None` cancels the request.
pub type PermissionAnswer = Option<String>;

/// Process-wide table of permission requests awaiting a user decision.
/// Cheap to clone — all clones share the same underlying table.
#[derive(Clone, Default)]
pub struct PermissionGate {
    pending: Arc<Mutex<HashMap<String, PendingPermission>>>,
}

#[derive(Default)]
pub(crate) struct PermissionAudit {
    pub session_id: String,
    pub window_label: String,
    pub tool_kind: String,
    pub option_kinds: HashMap<String, String>,
}

impl PermissionAudit {
    pub(crate) fn log(
        &self,
        request_id: &str,
        answer: &PermissionAnswer,
        source: &str,
        delivered: bool,
    ) {
        let kind = answer.as_ref().map_or("cancelled", |id| {
            self.option_kinds.get(id).map_or("unknown", String::as_str)
        });
        log::info!(target: "agentero::permission",
            "permission resolved session_id={:?} request_id={} tool_kind={} option_kind={} source={} window={:?} delivered={}",
            self.session_id, request_id, self.tool_kind, kind, source, self.window_label, delivered);
    }
}

struct PendingPermission {
    sender: oneshot::Sender<PermissionAnswer>,
    audit: PermissionAudit,
}

pub(crate) struct PermissionCleanup {
    gate: PermissionGate,
    request_id: String,
}

impl Drop for PermissionCleanup {
    fn drop(&mut self) {
        self.gate
            .cancel_pending(&self.request_id, "session-teardown");
    }
}

impl PermissionGate {
    pub fn new() -> Self {
        Self {
            pending: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Register a pending request; returns a receiver that resolves when the
    /// frontend answers (or the sender is dropped on cleanup).
    pub fn register(&self, request_id: &str) -> oneshot::Receiver<PermissionAnswer> {
        self.register_audited(request_id, PermissionAudit::default())
    }

    pub(crate) fn register_audited(
        &self,
        request_id: &str,
        audit: PermissionAudit,
    ) -> oneshot::Receiver<PermissionAnswer> {
        let (tx, rx) = oneshot::channel();
        let previous = self.pending.lock().ok().and_then(|mut g| {
            g.insert(
                request_id.to_owned(),
                PendingPermission { sender: tx, audit },
            )
        });
        if let Some(previous) = previous {
            previous
                .audit
                .log(request_id, &None, "duplicate-registration", false);
        }
        rx
    }

    /// Resolve a pending request with the user's choice. Returns false when the
    /// request is unknown (already answered / timed out).
    pub fn resolve(&self, request_id: &str, answer: PermissionAnswer) -> bool {
        self.resolve_from(request_id, answer, "internal")
    }

    pub(crate) fn resolve_from(
        &self,
        request_id: &str,
        answer: PermissionAnswer,
        source: &str,
    ) -> bool {
        let pending = self
            .pending
            .lock()
            .ok()
            .and_then(|mut g| g.remove(request_id));
        match pending {
            Some(pending) => {
                let delivered = pending.sender.send(answer.clone()).is_ok();
                pending.audit.log(request_id, &answer, source, delivered);
                delivered
            }
            None => {
                log::info!(target: "agentero::permission", "permission response ignored session_id=unknown request_id={:?} tool_kind=unknown option_kind=unknown source={} window=unknown reason=unknown-or-resolved", request_id, source);
                false
            }
        }
    }

    pub(crate) fn cleanup(&self, request_id: &str) -> PermissionCleanup {
        PermissionCleanup {
            gate: self.clone(),
            request_id: request_id.to_owned(),
        }
    }

    pub(crate) fn cancel_pending(&self, request_id: &str, source: &str) {
        let pending = self
            .pending
            .lock()
            .ok()
            .and_then(|mut g| g.remove(request_id));
        if let Some(pending) = pending {
            let delivered = pending.sender.send(None).is_ok();
            pending.audit.log(request_id, &None, source, delivered);
        }
    }
}

/// User decision for a pending elicitation.
#[derive(Debug, Clone)]
pub enum ElicitationAnswer {
    /// Accept with scalar or multi-select field values.
    Accept(BTreeMap<String, ElicitationFieldValue>),
    Decline,
    Cancel,
}

/// Process-wide table of elicitation requests awaiting a user decision.
#[derive(Clone, Default)]
pub struct ElicitationGate {
    pending: Arc<Mutex<HashMap<String, PendingElicitation>>>,
}

struct PendingElicitation {
    sender: oneshot::Sender<ElicitationAnswer>,
    session_id: String,
    window: String,
    tool_call_id: Option<String>,
}

pub(crate) struct ElicitationCleanup {
    gate: ElicitationGate,
    request_id: String,
}

impl Drop for ElicitationCleanup {
    fn drop(&mut self) {
        self.gate.resolve_from(
            &self.request_id,
            ElicitationAnswer::Cancel,
            "session-teardown",
        );
    }
}

impl ElicitationGate {
    pub fn new() -> Self {
        Self {
            pending: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn register(&self, request_id: &str) -> oneshot::Receiver<ElicitationAnswer> {
        self.register_audited(request_id, "unknown", "unknown", None)
    }

    pub(crate) fn register_audited(
        &self,
        request_id: &str,
        session_id: &str,
        window: &str,
        tool_call_id: Option<String>,
    ) -> oneshot::Receiver<ElicitationAnswer> {
        let (tx, rx) = oneshot::channel();
        let previous = if let Ok(mut g) = self.pending.lock() {
            g.insert(
                request_id.to_string(),
                PendingElicitation {
                    sender: tx,
                    session_id: session_id.to_owned(),
                    window: window.to_owned(),
                    tool_call_id,
                },
            )
        } else {
            None
        };
        if let Some(previous) = previous {
            let delivered = previous.sender.send(ElicitationAnswer::Cancel).is_ok();
            log::warn!(target: "agentero::permission", "elicitation replaced session_id={} request_id={} tool_call_id={:?} action=cancel source=duplicate-registration window={:?} delivered={}", previous.session_id, request_id, previous.tool_call_id, previous.window, delivered);
        }
        log::info!(target: "agentero::permission", "elicitation pending session_id={session_id} request_id={request_id} source=provider window={window:?}");
        rx
    }

    pub fn resolve(&self, request_id: &str, answer: ElicitationAnswer) -> bool {
        self.resolve_from(request_id, answer, "respond-command")
    }

    pub(crate) fn cleanup(&self, request_id: &str) -> ElicitationCleanup {
        ElicitationCleanup {
            gate: self.clone(),
            request_id: request_id.to_owned(),
        }
    }

    pub(crate) fn resolve_from(
        &self,
        request_id: &str,
        answer: ElicitationAnswer,
        source: &str,
    ) -> bool {
        let tx = self
            .pending
            .lock()
            .ok()
            .and_then(|mut g| g.remove(request_id));
        match tx {
            Some(pending) => {
                let action = match &answer {
                    ElicitationAnswer::Accept(_) => "accept",
                    ElicitationAnswer::Decline => "decline",
                    ElicitationAnswer::Cancel => "cancel",
                };
                let delivered = pending.sender.send(answer).is_ok();
                log::info!(target: "agentero::permission", "elicitation resolved session_id={} request_id={} tool_call_id={:?} action={} source={} window={:?} delivered={}", pending.session_id, request_id, pending.tool_call_id, action, source, pending.window, delivered);
                delivered
            }
            None => {
                log::info!(target: "agentero::permission", "elicitation response ignored session_id=unknown request_id={} action=unknown source={} window=unknown reason=unknown-or-resolved", request_id, source);
                false
            }
        }
    }
}

/// User decision for a pending Grok ask-user request.
#[derive(Debug, Clone)]
pub enum AskUserAnswer {
    /// Accepted: one answer string per question (multi-select joined with ", ").
    Accepted {
        answers: Vec<String>,
    },
    Cancelled,
}

/// Process-wide table of ask-user requests awaiting a UI decision.
#[derive(Clone, Default)]
pub struct AskUserGate {
    pending: Arc<Mutex<HashMap<String, oneshot::Sender<AskUserAnswer>>>>,
}

impl AskUserGate {
    pub fn new() -> Self {
        Self {
            pending: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn register(&self, request_id: &str) -> oneshot::Receiver<AskUserAnswer> {
        let (tx, rx) = oneshot::channel();
        if let Ok(mut g) = self.pending.lock() {
            g.insert(request_id.to_string(), tx);
        }
        rx
    }

    pub fn resolve(&self, request_id: &str, answer: AskUserAnswer) -> bool {
        let tx = self
            .pending
            .lock()
            .ok()
            .and_then(|mut g| g.remove(request_id));
        match tx {
            Some(tx) => tx.send(answer).is_ok(),
            None => false,
        }
    }
}
