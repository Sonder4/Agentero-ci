import { patchSettings, settingsStore } from "@/lib/settings/react-store";
import type { AgentPermissionMode } from "@/lib/settings/types";

export const PERMISSION_MODES = ["restricted", "ask", "auto"] as const;

export function setAgentPermissionMode(value: string): void {
	const mode = PERMISSION_MODES.find((mode) => mode === value);
	if (mode) patchSettings({ agentPermissionMode: mode });
}

export function nextAgentPermissionMode(
	mode: AgentPermissionMode,
): AgentPermissionMode {
	return PERMISSION_MODES[
		(PERMISSION_MODES.indexOf(mode) + 1) % PERMISSION_MODES.length
	];
}

export function cycleAgentPermissionMode(): void {
	setAgentPermissionMode(
		nextAgentPermissionMode(settingsStore.getState().agentPermissionMode),
	);
}
