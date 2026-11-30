import { readFile, readTextFile } from "@tauri-apps/plugin-fs";
import i18n from "@/i18n";
import { loadBridgeVaultFile } from "@/lib/bridge/pdf";
import {
	bridgeRelativePath,
	currentBridgeVault,
	invokeVaultRpc,
	isBridgeVaultPath,
} from "@/lib/bridge/vault-scope";
import type { VaultTreeNode_Serialize } from "@/lib/core/bindings";
import { normalizeLocalPath } from "@/lib/core/path";
import { isTauri } from "@/lib/core/tauri";
import {
	parseRemoteJoinedPath,
	remoteCacheFile,
	remoteList,
	remoteMkdir,
	remoteReadText,
	remoteRemove,
	remoteWriteBytes,
	remoteWriteText,
} from "@/lib/vault/remote/remote-vault";

export { isMarkdownPath, isTextOpenable } from "./path-kinds";

export type VaultTextSnapshot = { content: string; version: string | null };

export async function readVaultFileSnapshot(
	path: string,
): Promise<VaultTextSnapshot> {
	if (!isTauri()) {
		throw new Error(i18n.t("app:vault.readDesktopOnly"));
	}

	if (isBridgeVaultPath(path)) {
		const vault = currentBridgeVault(path);
		const relative = bridgeRelativePath(path, vault);
		if (!vault.capabilities.includes("vault_read_text_versioned")) {
			return {
				content: await invokeVaultRpc(path, "vault_read_text", {
					path: relative,
				}),
				version: null,
			};
		}
		return invokeVaultRpc(path, "vault_read_text_versioned", {
			path: relative,
		});
	}
	const remoteRead = parseRemoteJoinedPath(path);
	if (remoteRead) {
		if (!remoteRead.rel) throw new Error("invalid remote path");
		return {
			content: await remoteReadText(remoteRead.sessionId, remoteRead.rel),
			version: null,
		};
	}

	return {
		content: await readTextFile(normalizeLocalPath(path)),
		version: null,
	};
}

export async function readVaultFile(path: string): Promise<string> {
	return (await readVaultFileSnapshot(path)).content;
}

/**
 * Read a local or remote Vault file into an owned byte array.
 *
 * No defensive copy: plugin-fs `readFile` already returns a `Uint8Array`
 * owning a fresh, exactly-sized ArrayBuffer per call. Duplicating it doubled
 * peak memory on large PDFs; callers that need a bare `ArrayBuffer` normalize
 * ownership themselves (see `localFileToArrayBuffer`).
 */
export async function readVaultBytes(path: string): Promise<Uint8Array> {
	if (!isTauri()) {
		throw new Error(i18n.t("app:vault.readDesktopOnly"));
	}

	if (isBridgeVaultPath(path))
		return new Uint8Array(
			await (await loadBridgeVaultFile(path)).arrayBuffer(),
		);
	const remoteRead = parseRemoteJoinedPath(path);
	if (remoteRead) {
		if (!remoteRead.rel) throw new Error("invalid remote path");
		const localPath = await remoteCacheFile(
			remoteRead.sessionId,
			remoteRead.rel,
		);
		return readFile(localPath);
	}
	return readFile(normalizeLocalPath(path));
}

/** Write text file. By default the local write creates missing ancestor directories. */
export async function writeVaultFile(
	path: string,
	content: string,
	options: { recursiveParent?: boolean; expectedVersion?: string | null } = {},
): Promise<void> {
	if (!isTauri()) {
		throw new Error(i18n.t("app:vault.writeDesktopOnly"));
	}

	if (isBridgeVaultPath(path)) {
		const vault = currentBridgeVault(path);
		await invokeVaultRpc(path, "vault_write_text_versioned", {
			path: bridgeRelativePath(path, vault),
			content,
			expectedVersion: options.expectedVersion ?? null,
		});
		return;
	}
	const remoteWrite = parseRemoteJoinedPath(path);
	if (remoteWrite) {
		if (!remoteWrite.rel) throw new Error("invalid remote path");
		await remoteWriteText(remoteWrite.sessionId, remoteWrite.rel, content);
		return;
	}

	const { mkdir, writeTextFile } = await import("@tauri-apps/plugin-fs");
	path = normalizeLocalPath(path);
	const parent = path.replace(/[\\/][^\\/]+$/, "");
	if (parent && parent !== path) {
		try {
			await mkdir(parent, { recursive: options.recursiveParent ?? true });
		} catch {
			// Parent may already exist
		}
	}
	await writeTextFile(path, content);
}

/**
 * Create a text file only when `path` is still missing.
 *
 * Returns `false` — writing nothing — when the target already exists, so a flow
 * that derives the path from user input (a wikilink target, a new note) can
 * never truncate a file that is already there. {@link writeVaultFile}
 * overwrites by design; that is only correct for content the user already sees.
 */
export async function createVaultFile(
	path: string,
	content: string,
): Promise<boolean> {
	if (!isTauri()) {
		throw new Error(i18n.t("app:vault.writeDesktopOnly"));
	}

	const remote = parseRemoteJoinedPath(path);
	if (remote) {
		if (!remote.rel) throw new Error("invalid remote path");
		if (await vaultPathExists(path)) return false;
		await remoteWriteText(remote.sessionId, remote.rel, content);
		return true;
	}

	const { mkdir, writeTextFile } = await import("@tauri-apps/plugin-fs");
	path = normalizeLocalPath(path);
	const parent = path.replace(/[\\/][^\\/]+$/, "");
	if (parent && parent !== path) {
		try {
			await mkdir(parent, { recursive: true });
		} catch {
			// Parent may already exist
		}
	}
	try {
		await writeTextFile(path, content, { createNew: true });
	} catch (error) {
		// `createNew` refuses an existing file: report that as "already there"
		// instead of surfacing a raw filesystem error.
		if (await vaultPathExists(path)) return false;
		throw error;
	}
	return true;
}

/** Write binary file (creates parent dirs when possible). Used for Markdown `./assets/` images. */
export async function writeVaultBytes(
	path: string,
	bytes: Uint8Array,
	options: { createNew?: boolean } = {},
): Promise<void> {
	if (!isTauri()) {
		throw new Error(i18n.t("app:vault.writeDesktopOnly"));
	}
	if (isBridgeVaultPath(path))
		throw new Error(i18n.t("app:vault.pairedWriteUnsupported"));

	const remote = parseRemoteJoinedPath(path);
	if (options.createNew) {
		if (remote || path.toLowerCase().startsWith("content://"))
			throw new Error("Create-only binary writes require a local file path");
		const { writeFile } = await import("@tauri-apps/plugin-fs");
		await writeFile(normalizeLocalPath(path), bytes, { createNew: true });
		return;
	}
	if (remote) {
		if (!remote.rel) throw new Error("invalid remote path");
		await remoteWriteBytes(remote.sessionId, remote.rel, bytes);
		return;
	}

	const { mkdir, writeFile } = await import("@tauri-apps/plugin-fs");
	// Android save dialogs return a SAF `content://` document the user just
	// created; the fs plugin opens it through ContentResolver ("wt"). It has
	// no parent folder to create and must not be rewritten as a path.
	if (/^content:\/\//i.test(path)) {
		await writeFile(path, bytes);
		return;
	}
	path = normalizeLocalPath(path);
	const parent = path.replace(/[\\/][^\\/]+$/, "");
	if (parent && parent !== path) {
		try {
			await mkdir(parent, { recursive: true });
		} catch {
			// Parent may already exist
		}
	}
	await writeFile(path, bytes);
}

/**
 * Split a vault-relative path into parent dir + basename.
 * Empty `rel` (vault root) returns null.
 */
export function splitVaultRel(
	rel: string,
): { parent: string; name: string } | null {
	const normalized = rel.replace(/\\/g, "/").replace(/^\/+|\/+$/g, "");
	if (!normalized) return null;
	const slash = normalized.lastIndexOf("/");
	if (slash === -1) return { parent: "", name: normalized };
	return {
		parent: normalized.slice(0, slash),
		name: normalized.slice(slash + 1),
	};
}

/**
 * Whether a local or remote vault path exists.
 *
 * Remote paths (`remote:<sessionId>/…`) must not use `@tauri-apps/plugin-fs`
 * `exists` — those are pseudo-handles outside the local FS scope and would
 * fail (or throw), blocking create on remote vaults (issue #152).
 */
export async function vaultPathExists(path: string): Promise<boolean> {
	if (!isTauri()) {
		throw new Error(i18n.t("app:vault.readDesktopOnly"));
	}
	if (isBridgeVaultPath(path)) {
		const vault = currentBridgeVault(path);
		const relative = bridgeRelativePath(path, vault);
		const parts = splitVaultRel(relative);
		if (!parts) return true;
		const entries = await invokeVaultRpc<VaultTreeNode_Serialize[]>(
			path,
			"vault_tree_children",
			{ dirPath: parts.parent },
		);
		return entries.some((entry) => entry.path === relative);
	}

	const remote = parseRemoteJoinedPath(path);
	if (remote) {
		// Open session root always "exists".
		const parts = splitVaultRel(remote.rel);
		if (!parts) return true;
		try {
			const entries = await remoteList(remote.sessionId, parts.parent);
			return entries.some((e) => e.name === parts.name);
		} catch {
			// Missing parent → path does not exist.
			return false;
		}
	}

	const { exists } = await import("@tauri-apps/plugin-fs");
	return exists(normalizeLocalPath(path));
}

/** Create a directory (and parents) under the vault. */
export async function createVaultDirectory(path: string): Promise<void> {
	if (!isTauri()) {
		throw new Error(i18n.t("app:vault.writeDesktopOnly"));
	}
	if (isBridgeVaultPath(path))
		throw new Error(i18n.t("app:vault.pairedWriteUnsupported"));

	const remote = parseRemoteJoinedPath(path);
	if (remote) {
		if (!remote.rel) throw new Error("invalid remote path");
		await remoteMkdir(remote.sessionId, remote.rel);
		return;
	}

	const { mkdir } = await import("@tauri-apps/plugin-fs");
	await mkdir(normalizeLocalPath(path), { recursive: true });
}

/**
 * Remove a file or directory under the vault.
 * Directories are removed recursively (including non-empty).
 * Remote vaults use SFTP remove (no recycle bin in MVP).
 */
export async function removeVaultPath(path: string): Promise<void> {
	if (!isTauri()) {
		throw new Error(i18n.t("app:vault.writeDesktopOnly"));
	}
	const trimmed = path.trim();
	if (!trimmed || trimmed.startsWith("agentero:")) {
		throw new Error(i18n.t("sidebar:fileTree.deleteInvalid"));
	}
	if (isBridgeVaultPath(trimmed)) {
		const relative = bridgeRelativePath(trimmed, currentBridgeVault(trimmed));
		if (!relative) throw new Error(i18n.t("sidebar:fileTree.deleteInvalid"));
		await invokeVaultRpc(trimmed, "path_trash", { rels: [relative] });
		return;
	}
	const remote = parseRemoteJoinedPath(trimmed);
	if (remote) {
		if (!remote.rel) throw new Error("invalid remote path");
		await remoteRemove(remote.sessionId, remote.rel, true);
		return;
	}
	const { remove } = await import("@tauri-apps/plugin-fs");
	await remove(normalizeLocalPath(trimmed), { recursive: true });
}
