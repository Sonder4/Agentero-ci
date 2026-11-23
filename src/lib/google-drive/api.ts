import {
	commands,
	type DriveAccount,
	type DriveFile,
	type DrivePage,
} from "@/lib/core/bindings";
import { callResult } from "@/lib/core/ipc";

export type { DriveAccount, DriveFile, DrivePage };

export const gdriveAccounts = () => callResult(commands.gdriveAccounts);
export const gdriveConnect = (clientId: string, clientSecret: string) =>
	callResult(() => commands.gdriveConnect(clientId, clientSecret));
export const gdriveRename = (accountId: string, nickname: string) =>
	callResult(() => commands.gdriveRename(accountId, nickname));
export const gdriveDisconnect = (accountId: string) =>
	callResult(() => commands.gdriveDisconnect(accountId));
export const gdriveSetMobileAccess = (accountId: string, enabled: boolean) =>
	callResult(() => commands.gdriveSetMobileAccess(accountId, enabled));
export const gdriveList = (
	accountId: string,
	folderId: string | null,
	search: string | null,
	pageToken: string | null,
) =>
	callResult(() => commands.gdriveList(accountId, folderId, search, pageToken));
export const gdriveImport = (
	vaultPath: string,
	accountId: string,
	fileId: string,
) => callResult(() => commands.gdriveImport(vaultPath, accountId, fileId));
export const gdriveDownload = (
	vaultPath: string,
	accountId: string,
	fileId: string,
	destination: string,
) =>
	callResult(() =>
		commands.gdriveDownload(vaultPath, accountId, fileId, destination),
	);
export const gdriveCreateSyncFolder = (accountId: string, name: string) =>
	callResult(() => commands.gdriveCreateSyncFolder(accountId, name));

export const DRIVE_FOLDER_MIME = "application/vnd.google-apps.folder";
export function driveFileActions(mimeType: string) {
	return {
		importPdf: mimeType === "application/pdf",
		download: !mimeType.startsWith("application/vnd.google-apps."),
	};
}
