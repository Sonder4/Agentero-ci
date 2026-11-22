/**
 * Research / Writing mode of the main workspace. Each mode keeps its own dock
 * layout per window and Vault; the mode itself is remembered for the app.
 * Kept as a leaf so the layout persistence can read it.
 */

import { createStore } from "zustand/vanilla";
import { readJsonStorage, writeJsonStorage } from "@/lib/core/storage";

export type WorkspaceMode = "research" | "writing";

const MODE_STORAGE_KEY = "agentero.workspaceMode.v1";

function storedMode(): WorkspaceMode {
	return readJsonStorage<unknown>(MODE_STORAGE_KEY, null) === "writing"
		? "writing"
		: "research";
}

export const workspaceModeStore = createStore<{ mode: WorkspaceMode }>(() => ({
	mode: storedMode(),
}));

export function getWorkspaceMode(): WorkspaceMode {
	return workspaceModeStore.getState().mode;
}

/** Only the switch in `mode-switch.ts` calls this; it also swaps the layout. */
export function storeWorkspaceMode(mode: WorkspaceMode): void {
	workspaceModeStore.setState({ mode });
	writeJsonStorage(MODE_STORAGE_KEY, mode);
}
