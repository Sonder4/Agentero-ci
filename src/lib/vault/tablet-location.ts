/**
 * Tablet Vault location prompt: the welcome page and Vault menu ask where a
 * Vault lives (shared Documents/Agentero, App storage, or SAF import) before
 * handing a real path to the shared Vault actions.
 */

import { createStore } from "zustand/vanilla";
import i18n from "@/i18n";
import { notifyError } from "@/lib/core/notify";
import { joinPath } from "@/lib/core/path";
import {
	openStorageSettings,
	resolveTabletLocation,
	storageErrorMessage,
	type TabletAccessNotice,
	type TabletLocationChoice,
	toStorageError,
} from "@/lib/vault/android-storage";
import { ensureLocalFsScope } from "@/lib/vault/scope";

export type TabletLocationMode = "create" | "open";

export interface TabletLocationRequest {
	mode: TabletLocationMode;
	title?: string;
	resolve: (choice: TabletLocationChoice | null) => void;
}

export const tabletLocationStore = createStore<{
	request: TabletLocationRequest | null;
}>(() => ({ request: null }));

/** Open the location dialog; resolves null when it is dismissed. */
export function requestTabletLocation(
	mode: TabletLocationMode,
	title?: string,
): Promise<TabletLocationChoice | null> {
	return new Promise((resolve) => {
		tabletLocationStore.getState().request?.resolve(null);
		tabletLocationStore.setState({ request: { mode, title, resolve } });
	});
}

export function settleTabletLocation(
	choice: TabletLocationChoice | null,
): void {
	const { request } = tabletLocationStore.getState();
	tabletLocationStore.setState({ request: null });
	request?.resolve(choice);
}

/**
 * Ask for a location and resolve it to a real path. Cancel returns null.
 * Permanently denied storage access returns null after a toast that opens
 * system settings; other failures throw a translated Error.
 */
export async function pickTabletVault(
	mode: TabletLocationMode,
	title?: string,
): Promise<string | null> {
	const choice = await requestTabletLocation(mode, title);
	if (!choice) return null;
	try {
		const path = await resolveTabletLocation(choice);
		if (path) await ensureLocalFsScope(path);
		return path;
	} catch (error) {
		const err = toStorageError(error);
		if (err.code === "CANCELLED") return null;
		if (err.code === "PERMISSION_DENIED" && err.permanent) {
			notifyError(storageErrorMessage(err), {
				// Agentero's app details page in system settings (where the
				// storage permission is), not Agentero's settings window: it does
				// not go through settingsSectionOnThisDevice.
				action: {
					label: i18n.t("app:vault.storage.openSettings"),
					onClick: () => {
						void openStorageSettings().catch(() => undefined);
					},
				},
			});
			return null;
		}
		throw new Error(storageErrorMessage(err));
	}
}

/** Show a revoked / orphaned access notice with its fix action. */
export function showTabletAccessNotice(notice: TabletAccessNotice): void {
	notifyError(notice.message, {
		action: { label: notice.actionLabel, onClick: notice.onAction },
	});
}

const PRIVATE_VAULT_NAMES = ["Vault"];

/** Vaults in App storage (the pre-#40 default lives at <appData>/Vault). */
export async function listPrivateVaults(): Promise<string[]> {
	try {
		const [{ appDataDir }, { exists, readDir }] = await Promise.all([
			import("@tauri-apps/api/path"),
			import("@tauri-apps/plugin-fs"),
		]);
		const root = await appDataDir();
		await ensureLocalFsScope(root);
		const found = new Set<string>();
		for (const name of PRIVATE_VAULT_NAMES) {
			const path = joinPath(root, name);
			if (await exists(path)) found.add(path);
		}
		for (const entry of await readDir(root).catch(() => [])) {
			if (!entry.isDirectory || entry.name.startsWith(".")) continue;
			const path = joinPath(root, entry.name);
			if (await exists(joinPath(path, ".agentero"))) found.add(path);
		}
		return [...found].sort((a, b) => a.localeCompare(b));
	} catch {
		return [];
	}
}
