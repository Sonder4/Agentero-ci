import i18n from "@/i18n";
import { errorCode } from "@/lib/core/error";
import { logger } from "@/lib/core/logger";
import { notifyError } from "@/lib/core/notify";

export type DriveAction =
	| "accounts"
	| "list"
	| "attach"
	| "download"
	| "import";

const messages = {
	gdrive_destination_exists: "destinationExists",
	gdrive_invalid_destination: "invalidDestination",
	gdrive_reconnect: "reconnect",
	oauth_reconnect: "reconnect",
	oauth_client_rejected: "reconnect",
	gdrive_forbidden: "forbidden",
	vault_changed: "vaultChanged",
	local_only: "localOnly",
	gdrive_not_found: "notFound",
	gdrive_rate_limit: "rateLimit",
	gdrive_unsupported: "unsupported",
	gdrive_too_large: "tooLarge",
	gdrive_network: "network",
	gdrive_response: "network",
	gdrive_import_failed: "importFailed",
} as const;

export function driveFailureCode(
	error: unknown,
): keyof typeof messages | "internal" | "transport" {
	const raw =
		typeof error === "string"
			? error
			: (errorCode(error) ??
				(error instanceof Error ? error.message : undefined));
	if (raw && Object.hasOwn(messages, raw)) return raw as keyof typeof messages;
	return error instanceof TypeError ? "transport" : "internal";
}

export function driveOperationSucceeded(action: DriveAction): void {
	logger.info("Drive operation", { action, ok: true, code: "ok" });
}

export function reportDriveFailure(action: DriveAction, error: unknown): void {
	const code = driveFailureCode(error);
	logger.warn("Drive operation", { action, ok: false, code });
	const message =
		code === "internal" || code === "transport" ? code : messages[code];
	notifyError(i18n.t(`settings:googleDrive.errors.${message}`));
}
