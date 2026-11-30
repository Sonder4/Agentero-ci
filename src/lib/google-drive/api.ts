import {
	commands,
	type DriveAccount,
	type DriveFile,
	type DrivePage,
	type DriveScope,
} from "@/lib/core/bindings";
import { errorText } from "@/lib/core/error";
import { callResult } from "@/lib/core/ipc";

export type { DriveAccount, DriveFile, DrivePage };

export const gdriveAccounts = () => callResult(commands.gdriveAccounts);
/** True when this build ships a Google OAuth client (one-click connect). */
export const gdriveHasBuiltinClient = () =>
	callResult(commands.gdriveHasBuiltinClient);
/**
 * Browser sign-in. Omit both arguments to use the built-in client; pass a pair
 * to use the user's own OAuth client.
 */
export const gdriveConnect = (
	clientId?: string | null,
	clientSecret?: string | null,
) =>
	callResult(() =>
		commands.gdriveConnect(clientId ?? null, clientSecret ?? null),
	);
/**
 * Settings key for a failed connect. The host rejects with the domain code as
 * the message; a refused OAuth client gets its own hint, since signing in
 * again through the same client cannot help.
 */
export function gdriveConnectFailureKey(
	error: unknown,
): "googleDrive.connectFailed" | "googleDrive.connectClientRejected" {
	return errorText(error) === "oauth_client_rejected"
		? "googleDrive.connectClientRejected"
		: "googleDrive.connectFailed";
}
export const gdriveRename = (accountId: string, nickname: string) =>
	callResult(() => commands.gdriveRename(accountId, nickname));
export const gdriveDisconnect = (accountId: string) =>
	callResult(() => commands.gdriveDisconnect(accountId));
/** Report that an API call was refused for insufficient permission. */
export const gdriveReportInsufficientScopes = (accountId: string) =>
	callResult(() => commands.gdriveReportInsufficientScopes(accountId));
export const gdriveSetMobileAccess = (accountId: string, enabled: boolean) =>
	callResult(() => commands.gdriveSetMobileAccess(accountId, enabled));
export const gdriveList = (
	accountId: string,
	folderId: string | null,
	search: string | null,
	pageToken: string | null,
	scope: DriveScope = "myDrive",
) =>
	callResult(() =>
		commands.gdriveList(accountId, folderId, search, pageToken, scope),
	);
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
/**
 * Stage a fresh copy in the Vault cache and return its relative attachment path.
 */
export const gdriveCacheFile = (
	vaultPath: string,
	accountId: string,
	fileId: string,
) => callResult(() => commands.gdriveCacheFile(vaultPath, accountId, fileId));
export const gdriveCreateSyncFolder = (accountId: string, name: string) =>
	callResult(() => commands.gdriveCreateSyncFolder(accountId, name));

export const DRIVE_FOLDER_MIME = "application/vnd.google-apps.folder";
export function driveFileActions(mimeType: string) {
	return {
		importPdf: mimeType === "application/pdf",
		download: !mimeType.startsWith("application/vnd.google-apps."),
	};
}
