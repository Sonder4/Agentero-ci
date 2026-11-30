import { LoaderCircle } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import {
	PageTitle,
	SettingsGroup,
	SettingsRow,
} from "@/components/settings/settings-layout";
import { StatusDot } from "@/components/settings/status-dot";
import { Button } from "@/components/ui/button";
import { useVaultStore } from "@/hooks/use-app-stores";
import {
	type BridgeClientStatus,
	bridgeDisconnect,
	bridgeStatus,
	listenBridgeStatus,
} from "@/lib/bridge/client";
import { bridgeStatusErrorMessage } from "@/lib/bridge/errors";
import {
	bridgeVaultName,
	isBridgeVaultPath,
	requestBridgeVault,
} from "@/lib/bridge/vault-scope";
import { errorText } from "@/lib/core/error";
import { notifyError } from "@/lib/core/notify";
import { closeSettingsWindow } from "@/lib/shell/settings-window";

/**
 * Tablet only: the link to the paired computer. Same status source as the
 * Agent bridge gate (`bridge_status` + `bridge:status`); Connect reuses the
 * shell's pairing / Vault flow, Disconnect the phone sidebar's command.
 */
export function ComputerAccessPane() {
	const { t } = useTranslation(["settings", "agent"]);
	const vaultPath = useVaultStore((s) => s.vaultPath);
	const [status, setStatus] = useState<BridgeClientStatus | null>(null);
	// Reading the status failed: keep the last known status (so Disconnect
	// stays reachable) and say why instead of pretending to be unpaired.
	const [readFailed, setReadFailed] = useState(false);
	const [busy, setBusy] = useState(false);

	useEffect(() => {
		let active = true;
		let off: (() => void) | undefined;
		const refresh = () => {
			bridgeStatus()
				.then((next) => {
					if (!active) return;
					setStatus(next);
					setReadFailed(false);
				})
				.catch(() => {
					if (!active) return;
					setReadFailed(true);
					setStatus((prev) => prev ?? { connected: false, paired: false });
				});
		};
		listenBridgeStatus((next) => {
			if (!active) return;
			setStatus(next);
			setReadFailed(false);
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
	}, []);

	const checking = status === null;
	const connected = status?.connected === true;
	const vaultOpen = connected && isBridgeVaultPath(vaultPath);
	const vaultName =
		status?.vaultName ||
		(isBridgeVaultPath(vaultPath) ? bridgeVaultName(vaultPath) : undefined);

	const disconnect = async () => {
		setBusy(true);
		try {
			await bridgeDisconnect();
			// Disconnect only stops the live link; the pairing is kept, so read
			// the real status back instead of assuming "not paired".
			try {
				setStatus(await bridgeStatus());
				setReadFailed(false);
			} catch {
				setStatus((prev) => (prev ? { ...prev, connected: false } : prev));
			}
		} catch (error) {
			notifyError(t("computerAccess.disconnectFailed"), {
				description: errorText(error),
			});
		} finally {
			setBusy(false);
		}
	};

	const statusLabel = checking
		? t("computerAccess.status.checking")
		: !connected
			? t("computerAccess.status.disconnected")
			: vaultOpen
				? t("computerAccess.status.connected")
				: t("computerAccess.status.noVault");

	return (
		<>
			<PageTitle title={t("computerAccess.title")} />
			<SettingsGroup>
				<SettingsRow
					label={t("computerAccess.status.label")}
					description={
						readFailed
							? t("computerAccess.status.readFailed")
							: status?.lastError && !connected
								? (bridgeStatusErrorMessage(status) ?? status.lastError)
								: connected && !vaultOpen
									? t("agent:bridge.noVaultDescription")
									: !checking && !connected
										? t("agent:bridge.disconnectedTitle")
										: undefined
					}
				>
					<span
						data-computer-access-status={
							checking
								? "checking"
								: !connected
									? "disconnected"
									: vaultOpen
										? "connected"
										: "noVault"
						}
					>
						<StatusDot
							tone={
								checking
									? "idle"
									: !connected
										? "err"
										: vaultOpen
											? "ok"
											: "warn"
							}
							label={statusLabel}
						/>
					</span>
				</SettingsRow>
				{connected && status?.hostName ? (
					<SettingsRow label={t("computerAccess.computer")}>
						<span className="truncate text-muted-foreground text-sm">
							{status.hostName}
						</span>
					</SettingsRow>
				) : null}
				{connected && vaultName ? (
					<SettingsRow label={t("computerAccess.vault")}>
						<span className="truncate text-muted-foreground text-sm">
							{vaultName}
						</span>
					</SettingsRow>
				) : null}
				<SettingsRow
					label={t("computerAccess.actions")}
					description={
						connected ? undefined : t("agent:bridge.disconnectedDescription")
					}
				>
					<div className="flex flex-wrap items-center justify-end gap-2">
						{connected || status?.paired ? (
							<Button
								type="button"
								variant="outline"
								size="sm"
								disabled={busy}
								data-ui-action="settings.computerAccess.disconnect"
								onClick={() => void disconnect()}
							>
								{busy ? (
									<LoaderCircle
										data-icon="inline-start"
										className="animate-spin"
									/>
								) : null}
								{t("computerAccess.disconnect")}
							</Button>
						) : null}
						{vaultOpen ? null : (
							<Button
								type="button"
								size="sm"
								disabled={busy || checking}
								data-ui-action="settings.computerAccess.connect"
								onClick={() => {
									// Pairing opens its own dialog and opening the Vault switches
									// the main window: close the modal settings first either way
									// so nothing stacks over the result.
									closeSettingsWindow();
									requestBridgeVault();
								}}
							>
								{connected
									? t("agent:bridge.openVault")
									: t("agent:bridge.connect")}
							</Button>
						)}
					</div>
				</SettingsRow>
			</SettingsGroup>
		</>
	);
}
