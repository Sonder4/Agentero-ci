/**
 * Switch between the Research and Writing workspaces. Like a Vault switch,
 * the live dock layout is saved under the mode being left and the other
 * mode's layout is restored, so each mode keeps its own tabs.
 */

import { logger } from "@/lib/core/logger";
import { getVaultPath, setTreeSelectedPath } from "@/lib/vault/store";
import { dockHandle } from "@/lib/workspace/dock-registry";
import {
	getWorkspaceMode,
	storeWorkspaceMode,
	type WorkspaceMode,
} from "@/lib/workspace/mode";
import {
	clearClosedTabs,
	currentWindowLabel,
	replaceWorkspaceForVault,
} from "@/lib/workspace/store";
import { saveWorkspaceLayout } from "@/lib/workspace/tabs";

export function setWorkspaceMode(next: WorkspaceMode): void {
	const current = getWorkspaceMode();
	if (current === next) return;
	const vault = getVaultPath();
	if (vault) {
		const live = dockHandle()?.snapshotLayout?.();
		if (live) saveWorkspaceLayout(currentWindowLabel(), vault, live);
	}
	storeWorkspaceMode(next);
	logger.info("workspace mode", { from: current, to: next });
	if (!vault) return;
	const layout = replaceWorkspaceForVault(vault);
	dockHandle()?.restoreLayout(layout);
	clearClosedTabs();
	setTreeSelectedPath(null);
}

export function toggleWorkspaceMode(): void {
	setWorkspaceMode(getWorkspaceMode() === "writing" ? "research" : "writing");
}
