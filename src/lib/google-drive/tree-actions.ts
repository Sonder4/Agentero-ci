import i18n from "@/i18n";
import { notifySuccess } from "@/lib/core/notify";
import type { FileNode } from "@/lib/vault";
import { getVaultPath } from "@/lib/vault/store";
import { addFilePathToChat } from "@/lib/workspace/file-path-actions";
import { gdriveCacheFile, gdriveDownload, gdriveImport } from "./api";
import {
	driveOperationSucceeded,
	reportDriveFailure,
} from "./operation-result";
import { driveFileTarget } from "./tree";

export function driveTreeFiles(
	paths: string[],
	byPath: ReadonlyMap<string, FileNode>,
) {
	const files = new Map<
		string,
		{ name: string; accountId: string; fileId: string; importPdf: boolean }
	>();
	for (const path of paths) {
		const target = driveFileTarget(path);
		const node = byPath.get(path);
		if (!target || node?.kind !== "file") return [];
		files.set(`${target.accountId}/${target.fileId}`, {
			...target,
			name: node.name,
		});
	}
	return [...files.values()];
}

export type DriveTreeFiles = ReturnType<typeof driveTreeFiles>;

export async function runDriveTreeAction(
	action: "attach" | "download" | "import",
	files: DriveTreeFiles,
	vaultPath: string,
	directory = "",
): Promise<void> {
	const attached: string[] = [];
	for (const { accountId, fileId, name } of files) {
		try {
			if (getVaultPath() !== vaultPath) throw new Error("vault_changed");
			if (action === "attach") {
				attached.push(await gdriveCacheFile(vaultPath, accountId, fileId));
				if (getVaultPath() !== vaultPath) throw new Error("vault_changed");
				driveOperationSucceeded(action);
				continue;
			}
			if (action === "import") await gdriveImport(vaultPath, accountId, fileId);
			else {
				let leaf =
					name
						.replace(/[\p{Cc}\\/:*?<>|"]/gu, "_")
						.replace(/^[.\s]+|[.\s]+$/g, "") || fileId;
				if (/^(?:CON|PRN|AUX|NUL|(?:COM|LPT)[1-9¹²³])(?:\.|$)/i.test(leaf))
					leaf = `_${leaf}`;
				// A lone "/" is kept so the Host still rejects it as absolute.
				const folder = directory.replace(/(?<=[^\\/])[\\/]+$/, "");
				await gdriveDownload(
					vaultPath,
					accountId,
					fileId,
					folder ? `${folder}/${leaf}` : leaf,
				);
			}
			driveOperationSucceeded(action);
			notifySuccess(
				i18n.t(
					action === "import"
						? "settings:googleDrive.imported"
						: "settings:googleDrive.downloaded",
					{ name },
				),
			);
		} catch (error) {
			reportDriveFailure(action, error);
		}
	}
	if (attached.length && getVaultPath() === vaultPath) {
		addFilePathToChat(attached);
	}
}
