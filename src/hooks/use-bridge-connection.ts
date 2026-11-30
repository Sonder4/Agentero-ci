import { useEffect, useState } from "react";
import { useVaultStore } from "@/hooks/use-app-stores";
import { bridgeStatus, listenBridgeStatus } from "@/lib/bridge/client";
import { isTabletBridgeClient } from "@/lib/bridge/host-only";
import { isBridgeVaultPath } from "@/lib/bridge/vault-scope";

/**
 * Live "is the computer connected" for the tablet bridge, or null until the
 * first status read. Follows bridge status events and re-reads when the app
 * becomes visible again; a failed read counts as disconnected. With
 * `enabled` false no bridge call is made.
 */
export function useBridgeConnection(enabled: boolean): boolean | null {
	const [connected, setConnected] = useState<boolean | null>(null);

	useEffect(() => {
		if (!enabled) return;
		let active = true;
		let off: (() => void) | undefined;
		const refresh = () => {
			bridgeStatus()
				.then((status) => {
					if (active) setConnected(status.connected);
				})
				.catch(() => {
					if (active) setConnected(false);
				});
		};
		listenBridgeStatus((status) => {
			if (active) setConnected(status.connected);
		})
			.then((unlisten) => {
				if (active) off = unlisten;
				else unlisten();
			})
			.catch(() => undefined);
		refresh();
		const onVisible = () => {
			if (document.visibilityState === "visible") refresh();
		};
		document.addEventListener("visibilitychange", onVisible);
		return () => {
			active = false;
			off?.();
			document.removeEventListener("visibilitychange", onVisible);
		};
	}, [enabled]);

	return connected;
}

/**
 * Tablet only: true while layout analysis must not start. The analysis runs on
 * the tablet; only the paired computer's Vault needs the link, to read the PDF
 * and save the result. A local Vault and the desktop never block, and neither
 * does an unknown status (first read pending).
 */
export function useTabletNeedsComputer(): boolean {
	const vaultPath = useVaultStore((s) => s.vaultPath);
	const gated = isTabletBridgeClient() && isBridgeVaultPath(vaultPath);
	const connected = useBridgeConnection(gated);
	return gated && connected === false;
}
