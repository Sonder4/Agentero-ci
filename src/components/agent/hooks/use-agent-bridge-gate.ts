import { useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import { useVaultStore } from "@/hooks/use-app-stores";
import { useBridgeConnection } from "@/hooks/use-bridge-connection";
import { useAgentSessionStoreApi } from "@/lib/agent/agent-session-store";
import { isTabletBridgeClient } from "@/lib/bridge/host-only";
import { isBridgeVaultPath } from "@/lib/bridge/vault-scope";

/**
 * Whether the Agent can run on this device.
 *
 * The tablet has no local Agent: every run goes over the bridge to the paired
 * computer's Vault (see `workspace-transport`). Desktop and phone always get
 * "available".
 * - `checking`: first bridge status not read yet.
 * - `disconnected`: no live connection to the computer.
 * - `noVault`: connected, but the computer's Vault is not the open Vault.
 */
export type AgentBridgeGate =
	| "available"
	| "checking"
	| "disconnected"
	| "noVault";

export function isAgentBridgeBlocked(gate: AgentBridgeGate): boolean {
	return gate === "disconnected" || gate === "noVault";
}

export function useAgentBridgeGate(): AgentBridgeGate {
	const gated = isTabletBridgeClient();
	const vaultPath = useVaultStore((s) => s.vaultPath);
	const connected = useBridgeConnection(gated);

	if (!gated) return "available";
	if (connected === null) return "checking";
	if (!connected) return "disconnected";
	return isBridgeVaultPath(vaultPath) ? "available" : "noVault";
}

/**
 * When the computer link drops, turns still marked running never get a
 * terminal event. Fail them with a visible reason instead of spinning.
 */
export function useFailRunsOnBridgeLoss(
	gate: AgentBridgeGate,
	failSession: (sessionId: string, error: string) => void,
): void {
	const { t } = useTranslation("agent");
	const storeApi = useAgentSessionStoreApi();
	const failRef = useRef(failSession);
	failRef.current = failSession;

	useEffect(() => {
		if (!isAgentBridgeBlocked(gate)) return;
		const message = t("bridge.runDisconnected");
		for (const session of storeApi.getState().sessions) {
			if (session.status === "running") failRef.current(session.id, message);
		}
	}, [gate, storeApi, t]);
}
