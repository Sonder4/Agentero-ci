/**
 * Android tablet local Vault storage. Only folders this install created are
 * opened in place; everything else is copied in through the system folder
 * picker (SAF), so no broad storage permission is ever needed.
 *
 * - shared: Documents/Agentero/<Vault>, created by this install. Rust reads
 *   and writes it through plain paths (std::fs, catalog.sqlite, watcher).
 * - imported: a folder this install did not create (copied from a computer,
 *   left by an earlier install, edited by another App), copied through SAF
 *   into a new shared Vault. The original folder is never written.
 * - private: the App data directory. Removed on uninstall.
 *
 * Native side: VaultStoragePlugin.kt via the `android_storage_*` commands.
 */

import { invoke } from "@tauri-apps/api/core";
import { appDataDir } from "@tauri-apps/api/path";
import i18n from "@/i18n";
import { isBridgeVaultPath } from "@/lib/bridge/vault-scope";
import { notifyError } from "@/lib/core/notify";
import { displayPath, joinPath } from "@/lib/core/path";
import { readJsonStorage, writeJsonStorage } from "@/lib/core/storage";
import { isRemoteVaultHandle } from "@/lib/vault/remote/remote-vault";

export type TabletVaultSource = "shared" | "imported" | "private";

export type StoragePermission =
	| "not-required"
	| "granted"
	| "prompt"
	| "denied"
	| "denied-permanently";

export type StorageErrorCode =
	| "CANCELLED"
	| "PERMISSION_DENIED"
	| "PERMISSION_REVOKED"
	| "SHARED_UNAVAILABLE"
	| "IMPORT_FAILED"
	| "INVALID_PATH"
	| "UNSUPPORTED"
	| "UNKNOWN";

const ERROR_CODES = new Set<StorageErrorCode>([
	"CANCELLED",
	"PERMISSION_DENIED",
	"PERMISSION_REVOKED",
	"SHARED_UNAVAILABLE",
	"IMPORT_FAILED",
	"INVALID_PATH",
	"UNSUPPORTED",
	"UNKNOWN",
]);

export class TabletStorageError extends Error {
	readonly code: StorageErrorCode;
	/** Permission was denied with "don't ask again"; only system settings help. */
	readonly permanent: boolean;

	constructor(code: StorageErrorCode, message: string, permanent = false) {
		super(message || code);
		this.name = "TabletStorageError";
		this.code = code;
		this.permanent = permanent;
	}
}

/** Normalize a plugin rejection (`{code, message}`), string or Error. */
export function toStorageError(error: unknown): TabletStorageError {
	if (error instanceof TabletStorageError) return error;
	if (error && typeof error === "object") {
		const { code, message } = error as { code?: unknown; message?: unknown };
		const text = typeof message === "string" ? message : String(error);
		if (typeof code === "string" && ERROR_CODES.has(code as StorageErrorCode)) {
			return new TabletStorageError(code as StorageErrorCode, text);
		}
		return new TabletStorageError("UNKNOWN", text);
	}
	return new TabletStorageError(
		"UNKNOWN",
		typeof error === "string" ? error : String(error),
	);
}

/** User-facing text for any storage failure. */
export function storageErrorMessage(error: unknown): string {
	const err = toStorageError(error);
	switch (err.code) {
		case "PERMISSION_DENIED":
			return i18n.t(
				err.permanent
					? "app:vault.storage.permissionPermanent"
					: "app:vault.storage.permissionDenied",
			);
		case "PERMISSION_REVOKED":
			return i18n.t("app:vault.storage.permissionRevoked");
		case "SHARED_UNAVAILABLE":
			return i18n.t("app:vault.storage.sharedUnavailable");
		case "IMPORT_FAILED":
			return i18n.t("app:vault.storage.importFailed", { message: err.message });
		case "UNSUPPORTED":
			return i18n.t("app:vault.storage.unsupported");
		case "CANCELLED":
			return "";
		default:
			return i18n.t("app:vault.storage.unknown", { message: err.message });
	}
}

export interface SharedVaultEntry {
	name: string;
	path: string;
}

export interface TabletStorageInfo {
	sdkInt: number;
	sharedRoot: string;
	sharedAvailable: boolean;
	permission: StoragePermission;
	/** Vaults under Documents/Agentero this install can read and write. */
	sharedVaults: SharedVaultEntry[];
	/** Vaults left by an earlier install: visible but not writable in place. */
	orphanedVaults: SharedVaultEntry[];
}

export interface CopyResult {
	path: string;
	name: string;
	files: number;
	bytes: number;
	skipped?: string[];
}

async function call<T>(
	command: string,
	args?: Record<string, unknown>,
): Promise<T> {
	try {
		return await invoke<T>(command, args);
	} catch (error) {
		throw toStorageError(error);
	}
}

export async function getTabletStorageInfo(): Promise<TabletStorageInfo> {
	const info = await call<Partial<TabletStorageInfo>>("android_storage_info");
	return {
		sdkInt: info.sdkInt ?? 0,
		sharedRoot: info.sharedRoot ?? "",
		sharedAvailable: info.sharedAvailable ?? false,
		permission: info.permission ?? "prompt",
		sharedVaults: info.sharedVaults ?? [],
		orphanedVaults: info.orphanedVaults ?? [],
	};
}

function permissionUsable(permission: StoragePermission): boolean {
	return permission === "granted" || permission === "not-required";
}

/**
 * API 24-29 need WRITE_EXTERNAL_STORAGE for Documents/Agentero; API 30+
 * report "not-required". Asks at most once per call and throws
 * PERMISSION_DENIED (permanent after "don't ask again").
 */
export async function ensureSharedStorageAccess(
	info?: TabletStorageInfo,
): Promise<StoragePermission> {
	const current = (info ?? (await getTabletStorageInfo())).permission;
	if (permissionUsable(current)) return current;
	if (current === "denied-permanently") {
		throw new TabletStorageError("PERMISSION_DENIED", current, true);
	}
	const { permission } = await call<{ permission: StoragePermission }>(
		"android_storage_request_permission",
	);
	if (permissionUsable(permission)) return permission;
	throw new TabletStorageError(
		"PERMISSION_DENIED",
		permission,
		permission === "denied-permanently",
	);
}

export function openStorageSettings(): Promise<void> {
	return call<void>("android_storage_open_settings");
}

// ---------------------------------------------------------------------------
// Vault source registry (welcome page / Vault menu badges)

const SOURCES_KEY = "agentero-tablet-vault-sources";
type SourceMap = Record<string, TabletVaultSource>;

function sourceKey(path: string): string {
	return path.replace(/\\/g, "/").replace(/\/+$/, "");
}

function readSources(): SourceMap {
	const map = readJsonStorage<unknown>(SOURCES_KEY, {});
	return map && typeof map === "object" ? (map as SourceMap) : {};
}

export function rememberVaultSource(
	path: string,
	source: TabletVaultSource,
): void {
	const key = sourceKey(path);
	if (!key) return;
	writeJsonStorage(SOURCES_KEY, { ...readSources(), [key]: source });
}

export function forgetVaultSource(path: string): void {
	const next = readSources();
	delete next[sourceKey(path)];
	writeJsonStorage(SOURCES_KEY, next);
}

/** App sandbox: /data/user/N/<pkg>, /data/data/<pkg>, Android/data/<pkg>. */
export function isPrivateStoragePath(path: string): boolean {
	const p = sourceKey(path);
	return (
		/^\/data\/(user|user_de)\/\d+\//.test(`${p}/`) ||
		p.startsWith("/data/data/") ||
		/\/Android\/(data|obb)\//.test(`${p}/`)
	);
}

export function tabletVaultSource(path: string): TabletVaultSource {
	const recorded = readSources()[sourceKey(path)];
	if (recorded) return recorded;
	return isPrivateStoragePath(path) ? "private" : "shared";
}

// ---------------------------------------------------------------------------
// Location choice (welcome page / Vault menu)

export const DEFAULT_VAULT_NAME = "Vault";

// biome-ignore lint/suspicious/noControlCharactersInRegex: folder names must not contain control characters
const UNSAFE_NAME_CHARS = /[\\/:*?"<>|\u0000-\u001f]/g;

/** Same rules as the native side: no separators, no leading dots, ≤ 80 chars. */
export function sanitizeVaultName(raw: string | null | undefined): string {
	const cleaned = (raw ?? "")
		.replace(UNSAFE_NAME_CHARS, "_")
		.trim()
		.replace(/^\.+/, "")
		.slice(0, 80)
		.trim();
	return cleaned || DEFAULT_VAULT_NAME;
}

export type TabletLocationChoice =
	| { kind: "create-shared"; name: string }
	| { kind: "create-private"; name: string }
	| { kind: "open-path"; path: string; source?: TabletVaultSource }
	| { kind: "import" };

/**
 * Turn a location choice into a real Vault path for Rust.
 * Returns null when the user cancels the system folder picker.
 */
export async function resolveTabletLocation(
	choice: TabletLocationChoice,
): Promise<string | null> {
	switch (choice.kind) {
		case "create-shared":
			return createSharedVaultDir(choice.name);
		case "create-private": {
			const path = joinPath(await appDataDir(), sanitizeVaultName(choice.name));
			rememberVaultSource(path, "private");
			return path;
		}
		case "open-path":
			if (choice.source) rememberVaultSource(choice.path, choice.source);
			return choice.path;
		case "import": {
			const result = await importVaultTree();
			return result?.path ?? null;
		}
	}
}

/** Allocate a new directory under Documents/Agentero (never reuses a name). */
export async function createSharedVaultDir(name: string): Promise<string> {
	const info = await getTabletStorageInfo();
	if (!info.sharedAvailable) {
		throw new TabletStorageError("SHARED_UNAVAILABLE", info.sharedRoot);
	}
	await ensureSharedStorageAccess(info);
	const { path } = await call<{ path: string; name: string }>(
		"android_storage_ensure_shared_dir",
		{ name: sanitizeVaultName(name) },
	);
	rememberVaultSource(path, "shared");
	return path;
}

/**
 * SAF import (plan b): pick a folder, copy it into Documents/Agentero.
 * Returns null on cancel. Failures leave the source untouched and remove the
 * partial copy natively.
 */
export async function importVaultTree(): Promise<CopyResult | null> {
	await ensureSharedStorageAccess();
	let picked: { uri: string; name: string };
	try {
		picked = await call<{ uri: string; name: string }>(
			"android_storage_pick_tree",
		);
	} catch (error) {
		if (toStorageError(error).code === "CANCELLED") return null;
		throw error;
	}
	const result = await call<CopyResult>("android_storage_import_tree", {
		uri: picked.uri,
		name: sanitizeVaultName(picked.name),
	});
	rememberVaultSource(result.path, "imported");
	return result;
}

/** Copy an App-private Vault into Documents/Agentero; the source is kept. */
export async function copyPrivateVaultToShared(
	source: string,
): Promise<CopyResult> {
	await ensureSharedStorageAccess();
	const result = await call<CopyResult>("android_storage_copy_to_shared", {
		source,
		name: null,
	});
	rememberVaultSource(result.path, "shared");
	return result;
}

export async function deletePrivateVault(path: string): Promise<void> {
	await call<void>("android_storage_delete_private", { path });
	forgetVaultSource(path);
}

export interface SharedProbeResult {
	journalMode: string;
	wal: boolean;
	inotify: boolean;
	path: string;
}

/** Dev check: SQLite WAL and inotify on the shared FUSE mount. */
export function probeSharedStorage(): Promise<SharedProbeResult> {
	return call<SharedProbeResult>("android_storage_probe");
}

// ---------------------------------------------------------------------------
// Revoked / missing access

export interface TabletAccessNotice {
	message: string;
	actionLabel: string;
	onAction: () => void;
}

/**
 * Explain why a shared Vault cannot be used and offer the fix, or null when
 * access looks fine (the caller then runs its normal checks). Never deletes
 * or rewrites anything.
 */
export async function checkTabletVaultAccess(
	path: string,
	reopen: (path: string) => void,
): Promise<TabletAccessNotice | null> {
	if (
		isRemoteVaultHandle(path) ||
		isBridgeVaultPath(path) ||
		tabletVaultSource(path) === "private"
	) {
		return null;
	}
	let info: TabletStorageInfo;
	try {
		info = await getTabletStorageInfo();
	} catch {
		return null;
	}
	const shown = displayPath(path);
	if (!permissionUsable(info.permission)) {
		const permanent = info.permission === "denied-permanently";
		return {
			message: i18n.t("app:vault.storage.restoredNoAccess", { path: shown }),
			actionLabel: i18n.t(
				permanent
					? "app:vault.storage.openSettings"
					: "app:vault.storage.grantAccess",
			),
			onAction: () => {
				void (async () => {
					try {
						if (permanent) {
							await openStorageSettings();
							return;
						}
						await ensureSharedStorageAccess();
						reopen(path);
					} catch (error) {
						notifyStorageError(error);
					}
				})();
			},
		};
	}
	const key = sourceKey(path);
	if (info.orphanedVaults.some((entry) => sourceKey(entry.path) === key)) {
		return {
			message: i18n.t("app:vault.storage.orphanedVault", { path: shown }),
			actionLabel: i18n.t("app:vault.storage.reimport"),
			onAction: () => {
				void importVaultTree()
					.then((result) => {
						if (result) reopen(result.path);
					})
					.catch(notifyStorageError);
			},
		};
	}
	return null;
}

export function notifyStorageError(error: unknown): void {
	const message = storageErrorMessage(error);
	if (message) notifyError(message);
}

// ---------------------------------------------------------------------------
// Foreground rescan

const RESCAN_MIN_INTERVAL_MS = 5000;

/**
 * Other Apps edit Documents/Agentero through MediaProvider's FUSE daemon, so
 * inotify may miss their writes. Rescan the active shared Vault whenever the
 * App returns to the foreground.
 */
export function installTabletForegroundRescan(deps: {
	subscribe: (onChange: (active: boolean) => void) => () => void;
	getVaultPath: () => string | null;
	refresh: () => void;
	now?: () => number;
}): () => void {
	const now = deps.now ?? Date.now;
	let wasActive = true;
	let lastRun = 0;
	return deps.subscribe((active) => {
		const resumed = active && !wasActive;
		wasActive = active;
		if (!resumed) return;
		const path = deps.getVaultPath();
		if (
			!path ||
			isRemoteVaultHandle(path) ||
			isBridgeVaultPath(path) ||
			tabletVaultSource(path) === "private"
		) {
			return;
		}
		const at = now();
		if (at - lastRun < RESCAN_MIN_INTERVAL_MS) return;
		lastRun = at;
		deps.refresh();
	});
}
