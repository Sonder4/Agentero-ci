/**
 * Tablet-only Vault actions that need the shared activation flow: move an
 * App-private Vault to Documents/Agentero, and rescan shared Vaults when the
 * App returns to the foreground.
 */

import i18n from "@/i18n";
import { notifyAction, notifyError, notifySuccess } from "@/lib/core/notify";
import { displayPath } from "@/lib/core/path";
import { activateVault, refreshAll } from "@/lib/vault/actions";
import {
	copyPrivateVaultToShared,
	deletePrivateVault,
	installTabletForegroundRescan,
	notifyStorageError,
	probeSharedStorage,
	tabletVaultSource,
} from "@/lib/vault/android-storage";
import { ensureLocalFsScope } from "@/lib/vault/scope";
import { removeRecentVault } from "@/lib/vault/session";
import { subscribeShellActivity } from "@/lib/vault/shell-activity";
import {
	getVaultPath,
	refreshRecentVaults,
	setVaultBusy,
} from "@/lib/vault/store";
import { dirtyVaultPaths } from "@/lib/workspace/persistence";

/**
 * Copy the active App-private Vault into Documents/Agentero and switch to the
 * copy. The private copy is kept until the user deletes it from the toast.
 */
export async function moveActiveVaultToShared(): Promise<void> {
	const source = getVaultPath();
	if (!source || tabletVaultSource(source) !== "private") return;
	if (dirtyVaultPaths(source).length > 0) {
		notifyError(i18n.t("app:vault.storage.moveDirty"));
		return;
	}
	setVaultBusy(true);
	try {
		const result = await copyPrivateVaultToShared(source);
		await ensureLocalFsScope(result.path);
		await activateVault(result.path);
		removeRecentVault(source);
		refreshRecentVaults();
		notifyAction(
			i18n.t("app:vault.storage.moved", { path: displayPath(result.path) }),
			{
				actionLabel: i18n.t("app:vault.storage.deleteOriginal"),
				onAction: () => {
					if (getVaultPath() === source) return;
					void deletePrivateVault(source)
						.then(() =>
							notifySuccess(i18n.t("app:vault.storage.deletedOriginal")),
						)
						.catch(notifyStorageError);
				},
			},
		);
	} catch (error) {
		notifyStorageError(error);
	} finally {
		setVaultBusy(false);
	}
}

let uninstallRescan: (() => void) | null = null;

/** Rescan shared Vaults on resume; inotify may miss other Apps' writes. */
export function installTabletVaultRescan(): void {
	if (uninstallRescan) return;
	uninstallRescan = installTabletForegroundRescan({
		subscribe: subscribeShellActivity,
		getVaultPath,
		refresh: refreshAll,
	});
	if (import.meta.env.DEV && typeof window !== "undefined") {
		(
			window as unknown as { agenteroStorageProbe?: typeof probeSharedStorage }
		).agenteroStorageProbe = probeSharedStorage;
	}
}
