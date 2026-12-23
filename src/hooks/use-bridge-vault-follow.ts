/**
 * Keep mobile access serving the Vault this main window has open. The Host
 * binds one Vault when it starts, so a switch restarts it with the same host
 * name; paired devices reconnect on their own.
 */

import { useEffect } from "react";
import { useVaultStore } from "@/hooks/use-app-stores";
import { bridgeErrorMessage } from "@/lib/bridge/errors";
import { bridgeHostStatus, bridgeStart, bridgeStop } from "@/lib/bridge/host";
import {
	fetchSystemHostName,
	readSavedBridgeHostName,
	resolveBridgeHostName,
} from "@/lib/bridge/host-name";
import { errorText } from "@/lib/core/error";
import { notifyError } from "@/lib/core/notify";
import { isMobileApp, isTabletWorkspace, isTauri } from "@/lib/core/tauri";
import { isRemoteVaultHandle } from "@/lib/vault/remote/remote-vault";
import { getVaultPath } from "@/lib/vault/store";
import { currentWindowLabel } from "@/lib/workspace/store";

/** Compare a store path with the Host's canonical `\\?\` path. */
export function sameVaultPath(
	a: string | null | undefined,
	b: string | null | undefined,
): boolean {
	if (!a || !b) return false;
	const key = (path: string) =>
		path
			.replace(/^\\\\\?\\/, "")
			.replace(/\\/g, "/")
			.replace(/\/+$/, "")
			.toLowerCase();
	return key(a) === key(b);
}

function isMainWindow(): boolean {
	const label = currentWindowLabel();
	return label === "main" || label.startsWith("agentero-");
}

let generation = 0;

export function useBridgeVaultFollow(): void {
	const vaultPath = useVaultStore((s) => s.vaultPath);

	useEffect(() => {
		if (!isTauri() || isMobileApp() || isTabletWorkspace() || !isMainWindow())
			return;
		if (!vaultPath || isRemoteVaultHandle(vaultPath)) return;
		const run = ++generation;
		void (async () => {
			const status = await bridgeHostStatus();
			if (!status.enabled || sameVaultPath(status.vaultPath, vaultPath)) return;
			// Keep the running name, but drop a `tauri.localhost` left by an older
			// build in favour of the user's saved name or the default.
			const hostName = resolveBridgeHostName({
				running: status.hostName,
				saved: readSavedBridgeHostName(),
				system: await fetchSystemHostName(),
			});
			await bridgeStop();
			if (run !== generation || getVaultPath() !== vaultPath) return;
			await bridgeStart({ vaultPath, hostName });
		})().catch((error) =>
			notifyError(bridgeErrorMessage(error) ?? errorText(error)),
		);
	}, [vaultPath]);
}
