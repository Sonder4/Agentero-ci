import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useBridgeStatus } from "@/components/mobile/hooks/use-bridge-status";
import { usePairOfferLinks } from "@/components/mobile/hooks/use-pair-offer-links";
import { MobilePairing } from "@/components/mobile/mobile-pairing";
import { Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { bridgeStatus } from "@/lib/bridge/client";
import {
	identifyBridgeVault,
	isBridgeVaultPath,
	OPEN_BRIDGE_VAULT_EVENT,
} from "@/lib/bridge/vault-scope";
import { errorText } from "@/lib/core/error";
import { notifyError, notifyInfo, notifyWarning } from "@/lib/core/notify";
import { activateVault, refreshAll } from "@/lib/vault/actions";
import { isMarkdownPath } from "@/lib/vault/path-kinds";
import { getSavedTabletBridgeVault } from "@/lib/vault/session";
import { getVaultPath } from "@/lib/vault/store";
import { applyDiskChange } from "@/lib/workspace/persistence";
import { getTabs } from "@/lib/workspace/store";

async function refreshOpenVault(handle: string): Promise<void> {
	refreshAll();
	const prefix = `${handle}/`;
	const paths = new Set<string>();
	for (const tab of getTabs()) {
		if (
			(tab.mode === "text" ||
				tab.mode === "research-table" ||
				isMarkdownPath(tab.path)) &&
			tab.path.startsWith(prefix)
		) {
			paths.add(tab.path);
		}
		if (tab.notesPath?.startsWith(prefix)) paths.add(tab.notesPath);
	}
	// File events missed during a disconnect are not replayed. Reuse the desktop
	// reload path so dirty editors keep their drafts and use the same prompt.
	await Promise.all([...paths].map((path) => applyDiskChange(path)));
}

export function TabletVaultConnection() {
	const { t } = useTranslation("mobile");
	const {
		status,
		setStatus,
		refreshStatus,
		expectComputer,
		pairPending,
		clearPairPending,
		errorSeq,
	} = useBridgeStatus();
	const { connected, serverId } = status;
	const [open, setOpen] = useState(false);
	const [offer, setOffer] = useState<string | null>(null);
	const acceptOffer = useCallback((url: string) => {
		setOffer(url);
		setOpen(true);
	}, []);
	usePairOfferLinks(acceptOffer);
	// The computer no longer accepts this device: bring up pairing at once
	// instead of leaving the Vault on a link that will not come back.
	const needsRepair = status.needsRepair === true;
	useEffect(() => {
		if (needsRepair) setOpen(true);
	}, [needsRepair]);

	// `reopen` is false when called by the dialog itself: a pairing request that
	// is still waiting for approval must not bring back a dialog the user closed.
	const connect = useCallback(
		async (reopen = true) => {
			try {
				const native = await bridgeStatus();
				if (!native.connected) {
					if (reopen) setOpen(true);
					return;
				}
				// Connected is the end of pairing, whether or not a Vault is open on
				// the computer yet: close first so the dialog never outlives the link.
				setOpen(false);
				setOffer(null);
				const vault = await identifyBridgeVault(native);
				if (!vault) {
					// Connected, but the computer has nothing open to share: say so
					// instead of leaving the button looking broken. Right after
					// pairing (`reopen` false) this replaces the "connected" toast
					// as information, so it never reads like a failed connection;
					// asked for by the user, it stays a warning.
					if (reopen) {
						notifyWarning(t("connect.noVault"), { id: "bridge-no-vault" });
					} else {
						notifyInfo(t("connect.connectedNoVault"), {
							id: "bridge-progress",
						});
					}
					return;
				}
				if (getVaultPath() !== vault.handle) await activateVault(vault.handle);
				else await refreshOpenVault(vault.handle);
			} catch (error) {
				notifyError(errorText(error));
			}
		},
		[t],
	);

	// `bridgeConnect` returns as soon as the request is sent; approval on the
	// computer arrives later as a status event. Finish the dialog then, on the
	// relay or after a direct path, instead of waiting for a progress phase.
	// A request the user closed the dialog on keeps running in the background
	// (`awaiting`), so approving it later still opens the computer's Vault.
	const awaiting = useRef(false);
	// A pairing request was sent from this dialog and has not connected yet.
	const attempted = useRef(false);
	useEffect(() => {
		if (!connected || !(open || awaiting.current)) return;
		awaiting.current = false;
		attempted.current = false;
		void connect(false);
	}, [open, connected, connect]);

	useEffect(() => {
		const onOpen = () => void connect();
		window.addEventListener(OPEN_BRIDGE_VAULT_EVENT, onOpen);
		return () => window.removeEventListener(OPEN_BRIDGE_VAULT_EVENT, onOpen);
	}, [connect]);

	useEffect(() => {
		const path = getVaultPath();
		const expected = path ?? getSavedTabletBridgeVault();
		let active = true;
		if (!connected || isBridgeVaultPath(expected)) {
			void identifyBridgeVault({ connected, serverId })
				.then(async (vault) => {
					if (
						!active ||
						!vault ||
						vault.handle !== expected ||
						getVaultPath() !== path
					)
						return;
					if (path) await refreshOpenVault(path);
					else await activateVault(vault.handle);
				})
				.catch((error) => {
					if (active) notifyError(errorText(error));
				});
		}
		return () => {
			active = false;
		};
	}, [connected, serverId]);

	const onOpenChange = useCallback(
		(next: boolean) => {
			// Closing always wins. A request still waiting for approval keeps
			// running; the effect above finishes it when the computer approves.
			// `attempted` also covers a close before the code arrived.
			if (!next)
				awaiting.current =
					!connected && (attempted.current || pairPending !== null);
			setOpen(next);
		},
		[pairPending, connected],
	);
	const onAttempt = useCallback(() => {
		attempted.current = true;
		clearPairPending();
	}, [clearPairPending]);
	// A request that failed (denied, timed out, relay lost, or never sent) is
	// over. Forget it, or a later resume of the old pairing would count as its
	// approval and switch the user's current Vault.
	// Trade-off, on purpose: a paired link keeps reconnecting after an error
	// (an unpaired one stops until the user pairs again, and so does a paired
	// one the computer no longer accepts), so a reconnect that
	// later succeeds does not open the computer's Vault by itself. The user
	// opens it from the dialog or the Vault menu.
	const forgetAttempt = useCallback(() => {
		attempted.current = false;
		awaiting.current = false;
	}, []);
	useEffect(() => {
		if (errorSeq > 0) forgetAttempt();
	}, [errorSeq, forgetAttempt]);

	return (
		<Dialog open={open} onOpenChange={onOpenChange}>
			<DialogContent
				className="max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-lg"
				data-ui-action="bridge.pair.dialog"
			>
				<DialogTitle className="sr-only">{t("connect.title")}</DialogTitle>
				<MobilePairing
					presentation="tablet"
					status={status}
					pending={pairPending}
					errorSeq={errorSeq}
					initialOffer={offer}
					onStatus={setStatus}
					onDone={() => void connect(false)}
					onAttempt={onAttempt}
					onExpectComputer={expectComputer}
					onFailed={forgetAttempt}
					onRefreshStatus={() => void refreshStatus()}
				/>
			</DialogContent>
		</Dialog>
	);
}
