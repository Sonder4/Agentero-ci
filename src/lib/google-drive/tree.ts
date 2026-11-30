import type { FileNode } from "@/lib/vault";
import {
	DRIVE_FOLDER_MIME,
	type DriveAccount,
	type DriveFile,
	driveFileActions,
} from "./api";
import { DRIVE_SCOPES, type DriveScope } from "./scope";

export const DRIVE_VIRTUAL_ROOT = "agentero:gdrive";

export function isDriveVirtualPath(path: string): boolean {
	return (
		path === DRIVE_VIRTUAL_ROOT || path.startsWith(`${DRIVE_VIRTUAL_ROOT}/`)
	);
}

function node(path: string, name: string, kind: FileNode["kind"]): FileNode {
	return { id: path, path, name, kind };
}

export function driveAccountRootNodes(
	accounts: readonly DriveAccount[],
): FileNode[] {
	return accounts
		.filter((account) => account.status === "connected")
		.map((account) => {
			const path = `${DRIVE_VIRTUAL_ROOT}/${account.id}`;
			return {
				...node(path, account.nickname || account.label, "directory"),
				children: DRIVE_SCOPES.map((scope) => ({
					...node(`${path}/${scope}`, scope, "directory"),
					childrenPending: true,
				})),
			};
		});
}

export function driveListTarget(path: string) {
	if (!isDriveVirtualPath(path)) return null;
	const [, accountId, scope, ...segments] = path.split("/");
	if (!accountId || !DRIVE_SCOPES.includes(scope as DriveScope)) return null;
	const last = segments.at(-1);
	if (last && !last.startsWith("folder:")) return null;
	return {
		accountId,
		scope: scope as DriveScope,
		folderId: last?.slice(7) ?? null,
	};
}

export function driveFileTarget(path: string) {
	if (!isDriveVirtualPath(path)) return null;
	const [, accountId, , ...segments] = path.split("/");
	const [kind, fileId] = segments.at(-1)?.split(":") ?? [];
	return accountId && fileId && (kind === "file" || kind === "pdf")
		? { accountId, fileId, importPdf: kind === "pdf" }
		: null;
}

export function driveFilesToNodes(
	parent: string,
	files: readonly DriveFile[],
): FileNode[] {
	return files.map((file) => {
		if (file.mimeType === DRIVE_FOLDER_MIME) {
			return {
				...node(`${parent}/folder:${file.id}`, file.name, "directory"),
				childrenPending: true,
			};
		}
		const { importPdf, download } = driveFileActions(file.mimeType);
		const kind = importPdf ? "pdf" : download ? "file" : "native";
		return node(`${parent}/${kind}:${file.id}`, file.name, "file");
	});
}
