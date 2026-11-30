import { appDataDir } from "@tauri-apps/api/path";
import { open } from "@tauri-apps/plugin-dialog";
import { exists } from "@tauri-apps/plugin-fs";
import i18n from "@/i18n";
import { commands } from "@/lib/core/bindings";
import { callApi } from "@/lib/core/ipc";
import { joinPath } from "@/lib/core/path";
import { isTabletWorkspace, isTauri } from "@/lib/core/tauri";
import {
	remoteEnsureVault,
	remoteSessionIdFromHandle,
} from "@/lib/vault/remote/remote-vault";
import { ensureLocalFsScope } from "@/lib/vault/scope";
import type { CreateVaultResult } from "@/lib/vault/types";

const TABLET_LOCAL_VAULT = "Vault";

async function tabletLocalVaultPath(): Promise<string> {
	return joinPath(await appDataDir(), TABLET_LOCAL_VAULT);
}

export async function pickVaultDirectory(): Promise<string | null> {
	if (!isTauri()) {
		throw new Error(i18n.t("app:vault.openDesktopOnly"));
	}
	if (isTabletWorkspace()) {
		const path = await tabletLocalVaultPath();
		await ensureLocalFsScope(path);
		if (!(await exists(path))) {
			throw new Error(
				i18n.t("app:vault.restoredVaultMissing", { path: TABLET_LOCAL_VAULT }),
			);
		}
		return path;
	}

	const selected = await open({
		directory: true,
		multiple: false,
		title: i18n.t("app:vault.dialogTitle"),
	});

	if (selected === null) return null;
	const path = Array.isArray(selected) ? selected[0] : selected;
	return path ?? null;
}

/** Pick a directory that will be scaffolded as a new Agentero vault. */
export async function pickCreateVaultDirectory(
	title = i18n.t("app:vault.createDialogTitle"),
): Promise<string | null> {
	if (!isTauri()) {
		throw new Error(i18n.t("app:vault.createDesktopOnly"));
	}
	if (isTabletWorkspace()) return tabletLocalVaultPath();

	const selected = await open({
		directory: true,
		multiple: false,
		title,
	});

	if (selected === null) return null;
	const path = Array.isArray(selected) ? selected[0] : selected;
	return path ?? null;
}

/**
 * Scaffold a Agentero vault at `path` (Host: vault_create).
 * Creates papers/notes/.agentero, AGENTS.md, catalog.sqlite.
 * Does not create PAPERS.md / library.bib. Does not overwrite existing files.
 */
export async function createVault(
	path: string,
	locale?: string,
): Promise<CreateVaultResult> {
	if (!isTauri()) {
		throw new Error(i18n.t("app:vault.createDesktopOnly"));
	}

	const { logOp } = await import("@/lib/core/logger");
	return logOp("createVault", { path, locale }, async () => {
		const result = await callApi(
			() => commands.vaultCreate(path, locale ?? null),
			{ fallback: i18n.t("app:vault.createFailed") },
		);
		// Tablet creation skips the native folder picker, so grant the same
		// scope before opening the first file in the new Vault.
		if (isTabletWorkspace()) await ensureLocalFsScope(result.path || path);
		return result;
	});
}

/**
 * Idempotent ensure for an open vault (Host: vault_ensure).
 * Seeds missing bundled skills and updates only first-party skills whose bytes
 * still match a known bundled version. User-edited files are preserved.
 */
export async function ensureVault(
	path: string,
	locale?: string,
): Promise<CreateVaultResult> {
	if (!isTauri()) {
		throw new Error(i18n.t("app:vault.createDesktopOnly"));
	}

	const { logOp } = await import("@/lib/core/logger");
	return logOp("ensureVault", { path, locale }, async () => {
		const remoteSessionId = remoteSessionIdFromHandle(path);
		if (remoteSessionId) {
			return remoteEnsureVault(remoteSessionId, locale);
		}
		return callApi(() => commands.vaultEnsure(path, locale ?? null), {
			fallback: i18n.t("app:vault.createFailed"),
		});
	});
}

/**
 * Skill package ids newly written under `.agents/skills/<id>/…`
 * (from `CreateVaultResult.created`). Ignores top-level README/LICENSE.
 */
export function seededSkillIdsFromCreated(created: string[]): string[] {
	const ids = new Set<string>();
	for (const raw of created) {
		const rel = raw.replace(/\\/g, "/");
		const m = /^\.agents\/skills\/([^/]+)\//.exec(rel);
		if (m?.[1]) ids.add(m[1]);
	}
	return [...ids].sort((a, b) => a.localeCompare(b));
}
