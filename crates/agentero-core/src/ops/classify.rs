//! Exhaustive stability / permission / `since` for every catalog id.
//!
//! `since` follows stability: `"0"` for internal, `"1"` for experimental or
//! stable. A test fails when an id is missing or listed twice.

use super::{OpPermission, OpSpec, OpStability};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct OpClassification {
    pub id: &'static str,
    pub stability: OpStability,
    pub permission: OpPermission,
    pub since: &'static str,
}

const fn spec(
    id: &'static str,
    stability: OpStability,
    permission: OpPermission,
) -> OpClassification {
    let since = match stability {
        OpStability::Internal => "0",
        OpStability::Experimental | OpStability::Stable => "1",
    };
    OpClassification {
        id,
        stability,
        permission,
        since,
    }
}

pub(super) fn classifications() -> &'static [OpClassification] {
    TABLE
}

pub(super) fn apply(ops: &mut [OpSpec]) {
    for op in ops.iter_mut() {
        let Some(class) = classifications().iter().find(|c| c.id == op.id) else {
            continue;
        };
        op.stability = class.stability;
        op.permission = if super::is_plugin_operation_forbidden(&op.id) {
            OpPermission::Reserved
        } else {
            class.permission
        };
        op.since = class.since.to_string();
        op.plugin_handler = if op.permission == OpPermission::Reserved {
            None
        } else {
            crate::plugins::broker::handler_for(&op.id)
        };
    }
}

const TABLE: &[OpClassification] = &[
    spec("vault.search", OpStability::Stable, OpPermission::VaultRead),
    spec("page.read", OpStability::Stable, OpPermission::VaultRead),
    spec(
        "vault.create",
        OpStability::Internal,
        OpPermission::SystemWrite,
    ),
    spec("vault.list", OpStability::Stable, OpPermission::VaultRead),
    spec("paper.list", OpStability::Stable, OpPermission::VaultRead),
    spec("paper.get", OpStability::Stable, OpPermission::VaultRead),
    spec("paper.paths", OpStability::Stable, OpPermission::VaultRead),
    spec(
        "paper.semantic.status",
        OpStability::Internal,
        OpPermission::VaultRead,
    ),
    spec(
        "paper.semantic.rebuild",
        OpStability::Internal,
        OpPermission::CatalogWrite,
    ),
    spec(
        "paper.semantic.query",
        OpStability::Internal,
        OpPermission::VaultRead,
    ),
    spec(
        "paper.set_read",
        OpStability::Stable,
        OpPermission::CatalogWrite,
    ),
    spec(
        "paper.set_meta",
        OpStability::Stable,
        OpPermission::CatalogWrite,
    ),
    spec(
        "paper.tag.add",
        OpStability::Stable,
        OpPermission::CatalogWrite,
    ),
    spec(
        "paper.tag.rm",
        OpStability::Stable,
        OpPermission::CatalogWrite,
    ),
    spec(
        "paper.tag.set",
        OpStability::Stable,
        OpPermission::CatalogWrite,
    ),
    spec(
        "paper.tag.list",
        OpStability::Stable,
        OpPermission::VaultRead,
    ),
    spec(
        "paper.delete",
        OpStability::Internal,
        OpPermission::VaultDelete,
    ),
    spec("paper.move", OpStability::Stable, OpPermission::VaultWrite),
    spec("paper.add", OpStability::Internal, OpPermission::VaultWrite),
    spec(
        "net.download",
        OpStability::Experimental,
        OpPermission::VaultWrite,
    ),
    spec(
        "paper.download",
        OpStability::Internal,
        OpPermission::VaultWrite,
    ),
    spec(
        "paper.parse",
        OpStability::Internal,
        OpPermission::VaultWrite,
    ),
    spec("import.id", OpStability::Internal, OpPermission::VaultWrite),
    spec(
        "import.pdf",
        OpStability::Internal,
        OpPermission::VaultWrite,
    ),
    spec(
        "discover.arxiv",
        OpStability::Internal,
        OpPermission::NetworkProvider,
    ),
    spec("feed.list", OpStability::Internal, OpPermission::SystemRead),
    spec("feed.add", OpStability::Internal, OpPermission::SystemWrite),
    spec(
        "feed.remove",
        OpStability::Internal,
        OpPermission::SystemWrite,
    ),
    spec(
        "feed.refresh",
        OpStability::Internal,
        OpPermission::SystemWrite,
    ),
    spec(
        "feed.items",
        OpStability::Internal,
        OpPermission::SystemRead,
    ),
    spec(
        "feed.read",
        OpStability::Internal,
        OpPermission::SystemWrite,
    ),
    spec(
        "export.bib",
        OpStability::Internal,
        OpPermission::SystemWrite,
    ),
    spec("layout.list", OpStability::Stable, OpPermission::VaultRead),
    spec("layout.get", OpStability::Stable, OpPermission::VaultRead),
    spec("mark.list", OpStability::Internal, OpPermission::VaultRead),
    spec("mark.add", OpStability::Internal, OpPermission::VaultWrite),
    spec("mark.get", OpStability::Internal, OpPermission::VaultRead),
    spec(
        "mark.update",
        OpStability::Internal,
        OpPermission::VaultWrite,
    ),
    spec(
        "mark.delete",
        OpStability::Internal,
        OpPermission::VaultDelete,
    ),
    spec(
        "translate",
        OpStability::Internal,
        OpPermission::NetworkProvider,
    ),
    spec("doctor", OpStability::Internal, OpPermission::VaultWrite),
    spec(
        "doctor.wiki",
        OpStability::Internal,
        OpPermission::VaultWrite,
    ),
    spec(
        "paper.notes.get",
        OpStability::Stable,
        OpPermission::VaultRead,
    ),
    spec(
        "paper.notes.write",
        OpStability::Stable,
        OpPermission::VaultNotesWrite,
    ),
    spec(
        "paper.notes.fetch",
        OpStability::Experimental,
        OpPermission::VaultNotesWrite,
    ),
    spec("file.list", OpStability::Stable, OpPermission::VaultRead),
    spec("file.read", OpStability::Stable, OpPermission::VaultRead),
    spec("file.write", OpStability::Stable, OpPermission::VaultWrite),
    spec("file.move", OpStability::Internal, OpPermission::VaultWrite),
    spec(
        "file.delete",
        OpStability::Internal,
        OpPermission::VaultDelete,
    ),
    spec("open", OpStability::Internal, OpPermission::UiControl),
    spec("paper.open", OpStability::Internal, OpPermission::UiControl),
    spec("ui.open", OpStability::Internal, OpPermission::UiControl),
    spec("ui.close", OpStability::Internal, OpPermission::UiControl),
    spec("ui.window", OpStability::Internal, OpPermission::UiControl),
    spec("ui.split", OpStability::Internal, OpPermission::UiControl),
    spec(
        "ui.screenshot",
        OpStability::Internal,
        OpPermission::UiControl,
    ),
    spec(
        "ui.pdf-export",
        OpStability::Internal,
        OpPermission::UiControl,
    ),
    spec("describe", OpStability::Internal, OpPermission::VaultRead),
    spec(
        "table.query",
        OpStability::Internal,
        OpPermission::VaultRead,
    ),
    spec(
        "table.upsert",
        OpStability::Internal,
        OpPermission::VaultWrite,
    ),
    spec(
        "table.update_cells",
        OpStability::Internal,
        OpPermission::VaultWrite,
    ),
    spec(
        "lab.machines.list",
        OpStability::Experimental,
        OpPermission::VaultRead,
    ),
    spec(
        "lab.campaigns.list",
        OpStability::Experimental,
        OpPermission::VaultRead,
    ),
    spec(
        "lab.campaigns.get",
        OpStability::Experimental,
        OpPermission::VaultRead,
    ),
    spec(
        "lab.campaigns.create",
        OpStability::Experimental,
        OpPermission::VaultWrite,
    ),
    spec(
        "lab.runs.list",
        OpStability::Experimental,
        OpPermission::VaultRead,
    ),
    spec(
        "lab.machines.probe",
        OpStability::Experimental,
        OpPermission::SystemRead,
    ),
    spec(
        "lab.machines.exec",
        OpStability::Experimental,
        OpPermission::SystemWrite,
    ),
    spec(
        "lab.machines.add",
        OpStability::Experimental,
        OpPermission::SystemWrite,
    ),
    spec(
        "lab.machines.remove",
        OpStability::Experimental,
        OpPermission::SystemWrite,
    ),
    spec(
        "lab.campaigns.update",
        OpStability::Experimental,
        OpPermission::VaultWrite,
    ),
    spec(
        "lab.runs.propose",
        OpStability::Experimental,
        OpPermission::VaultWrite,
    ),
    spec(
        "lab.runs.start",
        OpStability::Experimental,
        OpPermission::VaultWrite,
    ),
    spec(
        "lab.runs.status",
        OpStability::Experimental,
        OpPermission::VaultWrite,
    ),
    spec(
        "lab.runs.logs",
        OpStability::Experimental,
        OpPermission::VaultRead,
    ),
    spec(
        "lab.runs.cancel",
        OpStability::Experimental,
        OpPermission::VaultWrite,
    ),
    spec(
        "lab.runs.decide",
        OpStability::Experimental,
        OpPermission::VaultWrite,
    ),
    spec(
        "lab.runs.metric",
        OpStability::Experimental,
        OpPermission::VaultWrite,
    ),
    spec(
        "oauth.accounts",
        OpStability::Experimental,
        OpPermission::OauthAccounts,
    ),
    spec(
        "oauth.setDefault",
        OpStability::Experimental,
        OpPermission::OauthAccounts,
    ),
    spec(
        "oauth.reportInsufficientScopes",
        OpStability::Experimental,
        OpPermission::OauthAccounts,
    ),
    spec(
        "oauth.connect",
        OpStability::Experimental,
        OpPermission::OauthConnect,
    ),
    spec(
        "oauth.disconnect",
        OpStability::Experimental,
        OpPermission::OauthConnect,
    ),
];
