import type { TFunction } from "i18next";
import {
	Copy,
	LoaderCircle,
	Power,
	ShieldCheck,
	Smartphone,
	Trash2,
} from "lucide-react";
import QRCode from "qrcode";
import {
	type ChangeEvent,
	type KeyboardEvent,
	useCallback,
	useEffect,
	useMemo,
	useRef,
	useState,
} from "react";
import { useTranslation } from "react-i18next";
import { ConnectionPathLabel } from "@/components/mobile/connection-path-label";
import {
	HelpLabel,
	PageTitle,
	SettingsGroup,
	SettingsRow,
} from "@/components/settings/settings-layout";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useSettings } from "@/hooks/use-app-stores";
import {
	bridgeErrorMessage,
	bridgeStatusErrorMessage,
} from "@/lib/bridge/errors";
import {
	type BridgeDevice,
	type BridgeStatus,
	bridgeDevices,
	bridgeHostStatus,
	bridgeOffer,
	bridgeRespondToPairing,
	bridgeRevokeDevice,
	bridgeStart,
	bridgeStop,
	listenHostStatus,
	listenPairingRequest,
	type PairingRequest,
} from "@/lib/bridge/host";
import {
	fetchSystemHostName,
	isPlaceholderHostName,
	readSavedBridgeHostName,
	resolveBridgeHostName,
	saveBridgeHostName,
} from "@/lib/bridge/host-name";
import { copyTextToClipboard } from "@/lib/core/clipboard";
import { errorText } from "@/lib/core/error";
import { notifyError } from "@/lib/core/notify";
import { isTauri } from "@/lib/core/tauri";
import { toSafeDisposer } from "@/lib/core/tauri-events";
import {
	type AppSettings,
	loadSettings,
	saveSettingsAsync,
} from "@/lib/settings";
import {
	isRemoteVaultHandle,
	remoteCacheClear,
} from "@/lib/vault/remote/remote-vault";
import { getRecentVaults } from "@/lib/vault/session";

/** Where the Vault mobile access would share came from. */
export type RemoteAccessVaultSource = "current" | "recent" | "none";

/**
 * The Vault mobile access should serve, and where it came from.
 *
 * `current` is the Vault the Settings window was opened for (or that the main
 * window opened since, see the pane). The window may also be opened without
 * one (command palette, tray, CLI) or for a remote Vault, which cannot be
 * shared: then the most recent local Vault is used (`recent`).
 * `currentIsRemote` says the main window has a remote Vault open.
 */
export function resolveRemoteAccessVault(
	vaultPath: string | null,
	recentVaults: readonly string[],
): {
	path: string | null;
	source: RemoteAccessVaultSource;
	currentIsRemote: boolean;
} {
	const currentIsRemote = Boolean(vaultPath && isRemoteVaultHandle(vaultPath));
	if (vaultPath && !currentIsRemote)
		return { path: vaultPath, source: "current", currentIsRemote };
	for (const candidate of recentVaults) {
		if (candidate && !isRemoteVaultHandle(candidate))
			return { path: candidate, source: "recent", currentIsRemote };
	}
	return { path: null, source: "none", currentIsRemote };
}

/**
 * Which Vault the pane should name, and whether it differs from the one the
 * main window has open now. While sharing runs, the Host's own `vaultPath` is
 * the truth; before that, the Vault a start would share.
 */
export function remoteAccessShareState(
	enabled: boolean,
	sharedVault: string | null | undefined,
	targetVault: string | null,
): { vaultPath: string | null; mismatch: boolean } {
	if (!enabled) return { vaultPath: targetVault, mismatch: false };
	const vaultPath = sharedVault || null;
	const mismatch = Boolean(
		vaultPath &&
			targetVault &&
			normalizeVaultKey(vaultPath) !== normalizeVaultKey(targetVault),
	);
	return { vaultPath, mismatch };
}

function normalizeVaultKey(path: string): string {
	return path.replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase();
}

/** Last path segment, for a short label (`F:\论文` → `论文`). */
export function vaultDisplayName(path: string): string {
	const trimmed = path.replace(/[\\/]+$/, "");
	const name = trimmed.split(/[\\/]/).pop();
	return name || trimmed || path;
}

/**
 * What to say when a Vault switch failed after the old share was stopped.
 * Without a known old Vault there is no name to quote, so the sentence
 * drops it instead of showing empty quotes.
 */
export function switchFailureMessage(
	t: TFunction<"settings">,
	previous: string | null,
	restored: boolean,
	error: string,
): string {
	if (!previous) return t("remoteAccess.vault.switchStoppedUnnamed", { error });
	return t(
		restored
			? "remoteAccess.vault.switchRestored"
			: "remoteAccess.vault.switchStopped",
		{ name: vaultDisplayName(previous), error },
	);
}

export function RemoteAccessPane({ vaultPath }: { vaultPath: string | null }) {
	const { t } = useTranslation("settings");
	const [status, setStatus] = useState<BridgeStatus | null>(null);
	const [devices, setDevices] = useState<BridgeDevice[]>([]);
	const [pending, setPending] = useState<PairingRequest[]>([]);
	const [offerUrl, setOfferUrl] = useState("");
	const [qrUrl, setQrUrl] = useState("");
	// Start from the saved name or the (filtered) page host; the system name
	// arrives asynchronously below and the running Host's name in refresh().
	const [hostName, setHostName] = useState(() =>
		resolveBridgeHostName({
			saved: readSavedBridgeHostName(),
			location: window.location.hostname,
		}),
	);
	// Where the field's value came from. Only a plain default may be replaced
	// by the system name: a saved, typed or running name always wins.
	const hostNameSource = useRef<"default" | "user" | "running">(
		readSavedBridgeHostName() ? "user" : "default",
	);
	const editHostName = (value: string) => {
		hostNameSource.current = "user";
		setHostName(value);
	};

	const savedRelay = {
		bridgeRelayEndpoint: useSettings((s) => s.bridgeRelayEndpoint),
		bridgeRelayAccessKey: useSettings((s) => s.bridgeRelayAccessKey),
	};
	// What was typed and is not saved yet.
	const [relayDraft, setRelayDraft] = useState<
		Partial<Pick<AppSettings, keyof typeof savedRelay>>
	>({});
	const relay = { ...savedRelay, ...relayDraft };
	const saveRelay = async () => {
		if (Object.keys(relayDraft).length === 0) return;
		await saveSettingsAsync({ ...loadSettings(), ...relayDraft });
		setRelayDraft({});
	};
	const relayField = (key: keyof typeof savedRelay) => {
		const commit = () =>
			void saveRelay().catch((error) => notifyError(errorText(error)));
		return {
			value: relay[key],
			onChange: (event: ChangeEvent<HTMLInputElement>) => {
				const { value } = event.currentTarget;
				setRelayDraft((draft) => ({ ...draft, [key]: value }));
			},
			onBlur: commit,
			onKeyDown: (event: KeyboardEvent) => {
				if (event.key === "Enter") commit();
			},
			disabled: status?.enabled,
			autoComplete: "off",
			spellCheck: false,
			className: "h-8 w-64 font-mono text-xs",
		};
	};

	useEffect(() => {
		let cancelled = false;
		void fetchSystemHostName().then((system) => {
			if (cancelled || !system || hostNameSource.current !== "default") return;
			setHostName(
				resolveBridgeHostName({
					system,
					location: window.location.hostname,
				}),
			);
		});
		return () => {
			cancelled = true;
		};
	}, []);
	const [busy, setBusy] = useState(false);
	// `busy` disables the buttons only after a re-render; an `agentero ui`
	// script can trigger the same action twice before that. One start, stop
	// or switch at a time.
	const inFlight = useRef(false);
	// The recent list lives in localStorage, written by the main window. It is
	// not reactive, so re-read it when another window writes storage or when
	// this one regains focus (the user switched Vaults in the main window).
	const [recentRevision, setRecentRevision] = useState(0);
	useEffect(() => {
		const bump = () => setRecentRevision((n) => n + 1);
		const onVisible = () => {
			if (document.visibilityState === "visible") bump();
		};
		window.addEventListener("storage", bump);
		window.addEventListener("focus", bump);
		document.addEventListener("visibilitychange", onVisible);
		return () => {
			window.removeEventListener("storage", bump);
			window.removeEventListener("focus", bump);
			document.removeEventListener("visibilitychange", onVisible);
		};
	}, []);
	// biome-ignore lint/correctness/useExhaustiveDependencies: recentRevision re-reads storage.
	const recentVaults = useMemo(() => getRecentVaults(), [recentRevision]);
	// `vaultPath` is only where this window started: it changes when Settings
	// is opened again from a window, not when the main window switches Vaults.
	// Opening a local Vault puts it first in the recent list, so a new first
	// entry after that is the Vault the main window has open now.
	const firstRecent = recentVaults[0] ?? null;
	const lastFirstRecent = useRef(firstRecent);
	const [followedVault, setFollowedVault] = useState<string | null>(null);
	useEffect(() => {
		if (firstRecent === lastFirstRecent.current) return;
		lastFirstRecent.current = firstRecent;
		if (firstRecent) setFollowedVault(firstRecent);
	}, [firstRecent]);
	// biome-ignore lint/correctness/useExhaustiveDependencies: a new opener's Vault replaces the followed one.
	useEffect(() => setFollowedVault(null), [vaultPath]);
	const resolved = resolveRemoteAccessVault(
		followedVault ?? vaultPath,
		recentVaults,
	);
	const targetVault = resolved.path;

	const refresh = useCallback(async () => {
		const next = await bridgeHostStatus();
		setStatus(next);
		setPending(next.pendingPairings);
		// While the Host runs, show the name the tablet actually sees. A Host
		// started by an older build may still carry `tauri.localhost`; keep the
		// pane's own default instead of echoing that back.
		const running = next.enabled ? next.hostName : undefined;
		if (running && !isPlaceholderHostName(running)) {
			hostNameSource.current = "running";
			setHostName(running);
		}
		if (!next.enabled) {
			setOfferUrl("");
			setQrUrl("");
			setDevices([]);
			return;
		}
		const [offer, savedDevices] = await Promise.all([
			bridgeOffer(),
			bridgeDevices(),
		]);
		setOfferUrl(offer.url);
		setQrUrl(
			await QRCode.toDataURL(offer.url, {
				errorCorrectionLevel: "M",
				margin: 1,
				width: 240,
			}),
		);
		setDevices(savedDevices.filter((device) => !device.revoked));
	}, []);

	useEffect(() => {
		if (!isTauri()) return;
		void refresh().catch((error) => notifyError(errorText(error)));
		const disposePairing = toSafeDisposer(
			listenPairingRequest((request) => {
				setPending((current) => [
					...current.filter((item) => item.requestId !== request.requestId),
					request,
				]);
			}),
		);
		const disposeStatus = toSafeDisposer(
			listenHostStatus(() => {
				void refresh().catch(() => undefined);
			}),
		);
		return () => {
			disposePairing();
			disposeStatus();
		};
	}, [refresh]);

	const start = async () => {
		if (!targetVault) {
			// Never fail silently: the button is disabled in this state, so this is
			// only a guard against a stale render.
			notifyError(t("remoteAccess.localVaultRequired"));
			return;
		}
		// An emptied or placeholder field falls back to a real default instead of
		// being sent as-is (the Host rejects an empty name).
		const name = resolveBridgeHostName({ saved: hostName });
		if (inFlight.current) return;
		inFlight.current = true;
		setBusy(true);
		try {
			await saveRelay();
			await bridgeStart({ vaultPath: targetVault, hostName: name });
			saveBridgeHostName(name);
			await refresh();
		} catch (error) {
			notifyError(bridgeErrorMessage(error) ?? errorText(error));
		} finally {
			inFlight.current = false;
			setBusy(false);
		}
	};

	const stop = async () => {
		if (inFlight.current) return;
		inFlight.current = true;
		setBusy(true);
		try {
			await bridgeStop();
			await refresh();
		} catch (error) {
			notifyError(errorText(error));
		} finally {
			inFlight.current = false;
			setBusy(false);
		}
	};

	/** Restart sharing on the Vault the main window has open now. */
	const switchVault = async () => {
		if (!targetVault || inFlight.current) return;
		inFlight.current = true;
		const previous = status?.vaultPath || null;
		const name = resolveBridgeHostName({ saved: hostName });
		setBusy(true);
		try {
			await bridgeStop();
		} catch (error) {
			notifyError(errorText(error));
			await refresh().catch(() => undefined);
			inFlight.current = false;
			setBusy(false);
			return;
		}
		try {
			await bridgeStart({ vaultPath: targetVault, hostName: name });
			saveBridgeHostName(name);
			await refresh();
		} catch (error) {
			// Sharing is stopped now and every paired device is cut off. Try to
			// put the old share back before saying anything.
			const reason = bridgeErrorMessage(error) ?? errorText(error);
			let restored = false;
			if (previous) {
				try {
					await bridgeStart({ vaultPath: previous, hostName: name });
					restored = true;
				} catch {
					// Reported below as "stopped".
				}
			}
			// Stop may not have emitted a status event: read the real state so
			// the pane never shows a share that no longer runs.
			await refresh().catch(() => undefined);
			notifyError(switchFailureMessage(t, previous, restored, reason));
		} finally {
			inFlight.current = false;
			setBusy(false);
		}
	};

	const respond = async (request: PairingRequest, allowed: boolean) => {
		try {
			await bridgeRespondToPairing(request.requestId, allowed);
			setPending((current) =>
				current.filter((item) => item.requestId !== request.requestId),
			);
			await refresh();
		} catch (error) {
			notifyError(errorText(error));
		}
	};

	const revoke = async (deviceId: string) => {
		try {
			await bridgeRevokeDevice(deviceId);
			await refresh();
		} catch (error) {
			notifyError(errorText(error));
		}
	};

	const enabled = status?.enabled === true;
	const unavailable = !targetVault;
	const shared = remoteAccessShareState(
		enabled,
		status?.vaultPath,
		targetVault,
	);
	return (
		<>
			<PageTitle
				title={t("remoteAccess.title")}
				actions={
					<div className="flex items-center gap-3">
						{/* A running share stays visible and stoppable even when no
						    local Vault resolves any more. */}
						{unavailable && !enabled ? null : (
							<>
								<span className="flex items-center gap-2 text-muted-foreground text-xs">
									<span
										className={`size-2 rounded-full ${status?.online ? "bg-emerald-500" : "bg-muted-foreground/50"}`}
									/>
									{status?.online
										? t("remoteAccess.status.online")
										: t("remoteAccess.status.offline")}
								</span>
								{status?.online
									? status.connections.map((connection) => (
											<ConnectionPathLabel
												key={connection.id}
												connection={connection}
												className="text-muted-foreground text-xs"
											/>
										))
									: null}
							</>
						)}
						{shared.vaultPath ? (
							<span
								className="max-w-40 truncate text-muted-foreground text-xs"
								data-remote-access-vault={shared.vaultPath}
								title={shared.vaultPath}
							>
								{t(
									enabled
										? "remoteAccess.vault.sharing"
										: "remoteAccess.vault.willShare",
									{ name: vaultDisplayName(shared.vaultPath) },
								)}
							</span>
						) : null}
						{/* Disabled rather than hidden when there is no Vault: a missing
						    button reads as a broken page, a disabled one explains itself. */}
						<Button
							type="button"
							size="sm"
							data-ui-action="settings.remoteAccess.toggle"
							onClick={enabled ? stop : start}
							disabled={busy || (!enabled && unavailable)}
						>
							{busy ? (
								<LoaderCircle className="size-4 animate-spin" />
							) : (
								<Power className="size-4" />
							)}
							{status?.enabled
								? t("remoteAccess.stop")
								: t("remoteAccess.start")}
						</Button>
					</div>
				}
			/>
			{shared.mismatch && targetVault ? (
				<div
					role="status"
					data-remote-access-mismatch
					className="mb-4 flex flex-wrap items-center gap-2 rounded-md border px-3 py-2 text-sm"
				>
					<span className="min-w-0 flex-1 text-muted-foreground">
						{t(
							resolved.source === "current"
								? "remoteAccess.vault.mismatch"
								: "remoteAccess.vault.mismatchRecent",
							{
								shared: vaultDisplayName(shared.vaultPath ?? ""),
								current: vaultDisplayName(targetVault),
							},
						)}
					</span>
					<Button
						type="button"
						size="sm"
						variant="outline"
						disabled={busy}
						data-ui-action="settings.remoteAccess.switchVault"
						onClick={() => void switchVault()}
					>
						{t(
							resolved.source === "current"
								? "remoteAccess.vault.switch"
								: "remoteAccess.vault.switchRecent",
						)}
					</Button>
				</div>
			) : null}
			{!enabled &&
			targetVault &&
			resolved.source === "recent" &&
			resolved.currentIsRemote ? (
				<p
					role="status"
					data-remote-access-remote-current
					className="mb-4 text-muted-foreground text-sm"
				>
					{t("remoteAccess.vault.remoteCurrent", {
						name: vaultDisplayName(targetVault),
					})}
				</p>
			) : null}
			{unavailable && !enabled ? (
				<p className="text-muted-foreground text-sm leading-relaxed">
					{t("remoteAccess.localVaultRequired")}
				</p>
			) : (
				<>
					<SettingsGroup>
						<SettingsRow
							label={t("remoteAccess.hostName.label")}
							htmlFor="bridge-host-name"
						>
							<Input
								id="bridge-host-name"
								value={hostName}
								onChange={(event) => editHostName(event.target.value)}
								disabled={status?.enabled}
								className="h-8 w-44"
							/>
						</SettingsRow>
						<SettingsRow
							label={
								<HelpLabel
									label={t("remoteAccess.relay.endpoint")}
									help={t("remoteAccess.relay.help")}
								/>
							}
						>
							<Input
								aria-label={t("remoteAccess.relay.endpoint")}
								data-ui-action="settings.remoteAccess.relayEndpoint"
								placeholder="relay.example.com:2054"
								{...relayField("bridgeRelayEndpoint")}
							/>
						</SettingsRow>
						<SettingsRow
							label={t("remoteAccess.relay.accessKey")}
							htmlFor="bridge-relay-access-key"
						>
							<Input
								id="bridge-relay-access-key"
								type="password"
								data-ui-action="settings.remoteAccess.relayAccessKey"
								// Select the mask, so typing replaces it as a whole.
								onFocus={(event) => event.currentTarget.select()}
								{...relayField("bridgeRelayAccessKey")}
							/>
						</SettingsRow>
					</SettingsGroup>
					{status?.lastError ? (
						<p className="mb-5 text-destructive text-xs">
							{bridgeStatusErrorMessage(status) ?? status.lastError}
						</p>
					) : null}
					{status?.enabled && offerUrl ? (
						<SettingsGroup>
							<div className="flex items-center gap-5 px-3.5 py-4">
								{qrUrl ? (
									<img
										src={qrUrl}
										alt={t("remoteAccess.qrAlt")}
										className="size-32 shrink-0 border"
									/>
								) : (
									<div className="grid size-32 place-items-center border">
										<Smartphone className="size-5 text-muted-foreground" />
									</div>
								)}
								<div className="min-w-0 space-y-3">
									<p className="font-medium text-sm">
										{t("remoteAccess.pairing.title")}
									</p>
									<Button
										type="button"
										variant="outline"
										size="sm"
										onClick={() =>
											void copyTextToClipboard(offerUrl, {
												successMessage: t("remoteAccess.copied"),
												errorMessage: t("remoteAccess.copyFailed"),
											})
										}
									>
										<Copy className="size-3.5" />
										{t("remoteAccess.copyLink")}
									</Button>
								</div>
							</div>
						</SettingsGroup>
					) : null}
					{pending.length > 0 ? (
						<SettingsGroup>
							{pending.map((request) => (
								<div
									key={request.requestId}
									className="flex items-center justify-between gap-4 border-b px-3.5 py-3 last:border-b-0"
								>
									<div className="min-w-0">
										<p className="font-medium text-sm">
											{t("remoteAccess.request.title", {
												device: request.deviceName,
											})}
										</p>
										<p className="mt-0.5 font-mono text-muted-foreground text-xs">
											{t("remoteAccess.request.code", {
												code: request.verificationCode,
											})}
										</p>
									</div>
									<div className="flex shrink-0 gap-2">
										<Button
											type="button"
											variant="outline"
											size="sm"
											onClick={() => void respond(request, false)}
										>
											{t("remoteAccess.deny")}
										</Button>
										<Button
											type="button"
											size="sm"
											onClick={() => void respond(request, true)}
										>
											<ShieldCheck className="size-3.5" />
											{t("remoteAccess.approve")}
										</Button>
									</div>
								</div>
							))}
						</SettingsGroup>
					) : null}
					{status?.enabled && devices.length > 0 ? (
						<SettingsGroup>
							{devices.map((device) => (
								<div
									key={device.deviceId}
									className="flex items-center justify-between gap-3 border-b px-3.5 py-2.5 last:border-b-0"
								>
									<div className="min-w-0">
										<p className="truncate text-sm">{device.name}</p>
										<p className="truncate text-muted-foreground text-xs">
											{device.deviceId}
										</p>
									</div>
									<Button
										type="button"
										variant="ghost"
										size="icon-sm"
										aria-label={t("remoteAccess.devices.revoke", {
											device: device.name,
										})}
										onClick={() => void revoke(device.deviceId)}
									>
										<Trash2 className="size-3.5" />
									</Button>
								</div>
							))}
						</SettingsGroup>
					) : null}
				</>
			)}
			<RemoteCacheSettingsBlock />
		</>
	);
}

function RemoteCacheSettingsBlock() {
	const { t } = useTranslation("settings");
	const [busy, setBusy] = useState(false);

	const onClear = async () => {
		if (!isTauri() || busy) return;
		setBusy(true);
		try {
			await remoteCacheClear();
		} catch (e) {
			notifyError(
				e instanceof Error ? e.message : t("remoteAccess.cache.clearFailed"),
			);
		} finally {
			setBusy(false);
		}
	};

	return (
		<div className="mt-4">
			<p className="mb-2 px-0.5 font-medium text-sm">
				{t("remoteAccess.cache.section")}
			</p>
			<SettingsGroup>
				<SettingsRow label={t("remoteAccess.cache.label")}>
					<Button
						type="button"
						variant="outline"
						size="sm"
						className="h-8"
						disabled={busy || !isTauri()}
						onClick={() => void onClear()}
					>
						{busy
							? t("remoteAccess.cache.clearing")
							: t("remoteAccess.cache.clear")}
					</Button>
				</SettingsRow>
			</SettingsGroup>
		</div>
	);
}
