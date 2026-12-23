import i18n from "@/i18n";
import { errorCode, errorText } from "@/lib/core/error";

const messageKeys = {
	vault_write_conflict: "mobile:bridgeErrors.writeConflict",
	bridge_marks_changed: "mobile:bridgeErrors.marksChanged",
	bridge_not_found: "mobile:bridgeErrors.notFound",
	trash_item_not_found: "mobile:bridgeErrors.trashNotFound",
	unauthorized: "mobile:bridgeErrors.unauthorized",
	bridge_permission_denied: "mobile:bridgeErrors.permissionDenied",
	bridge_import_too_large: "mobile:bridgeErrors.importTooLarge",
	bridge_file_too_large: "mobile:bridgeErrors.fileTooLarge",
	bridge_marks_too_large: "mobile:bridgeErrors.marksTooLarge",
	writing_too_large: "mobile:bridgeErrors.writingTooLarge",
	bridge_unsupported: "mobile:bridgeErrors.unsupported",
	// Any RPC can lose its answer; the "result unknown, refresh first" notice
	// is only for the deduplicated writes (`outcomeUnknownMessage`).
	bridge_outcome_unknown: "mobile:bridgeErrors.connectionDropped",
	requests_busy: "mobile:bridgeErrors.requestsBusy",
	bridge_operations_busy: "mobile:bridgeErrors.operationsBusy",
	pairing_cooldown: "mobile:bridgeErrors.pairingCooldown",
	pairing_busy: "mobile:bridgeErrors.pairingBusy",
	pairing_replaced: "mobile:bridgeErrors.pairingReplaced",
	pairing_timeout: "mobile:bridgeErrors.pairingTimeout",
	pairing_declined: "mobile:bridgeErrors.pairingDeclined",
	pairing_ended: "mobile:bridgeErrors.pairingEnded",
	pairing_invalid: "mobile:bridgeErrors.pairingInvalid",
	pairing_store_failed: "mobile:bridgeErrors.pairingStoreFailed",
	auth_timeout: "mobile:bridgeErrors.authTimeout",
	bridge_not_sent: "mobile:bridgeErrors.notSent",
	bridge_relay_not_configured: "mobile:bridgeErrors.relayNotConfigured",
	bridge_relay_unauthorized: "mobile:bridgeErrors.relayUnauthorized",
} as const;

/**
 * Close codes the Relay sends (server/agentero-relay/relay.mjs). The Host and
 * the tablet surface them as `Relay closed (<code>): <reason>`, which is raw
 * English; map the common ones to a sentence the user can act on.
 */
const relayCloseKeys = {
	1001: "mobile:bridgeErrors.relayRestarting",
	1008: "mobile:bridgeErrors.relayInvalidOffer",
	1009: "mobile:bridgeErrors.relayOverloaded",
	1013: "mobile:bridgeErrors.hostOffline",
} as const;

const RELAY_CLOSED = /Relay closed \((\d{4})\)/;
const RELAY_HANDSHAKE = /Relay closed during E2EE handshake/i;

/** Localized text for a raw Relay close message, or undefined when unknown. */
export function relayCloseMessage(
	message: string | null | undefined,
): string | undefined {
	if (!message) return undefined;
	if (RELAY_HANDSHAKE.test(message)) {
		return i18n.t("mobile:bridgeErrors.relayHandshake");
	}
	const code = RELAY_CLOSED.exec(message)?.[1];
	if (!code || !Object.hasOwn(relayCloseKeys, code)) return undefined;
	return i18n.t(relayCloseKeys[Number(code) as keyof typeof relayCloseKeys]);
}

function codeMessage(error: unknown): string | undefined {
	const code = errorCode(error);
	if (!code || !Object.hasOwn(messageKeys, code)) return undefined;
	return i18n.t(messageKeys[code as keyof typeof messageKeys]);
}

/**
 * Localized text for the bridge status `lastError`: by its code first (a
 * pairing refusal, unauthorized), then as a Relay close message. Undefined
 * when neither is known, so the caller shows the raw text.
 */
export function bridgeStatusErrorMessage(status: {
	lastError?: string;
	lastErrorCode?: string;
}): string | undefined {
	if (!status.lastError) return undefined;
	return (
		codeMessage({ code: status.lastErrorCode }) ??
		relayCloseMessage(status.lastError)
	);
}

/**
 * What the pairing screen shows for the status `lastError`: the app's own
 * sentence when its code or Relay close is known. `describe` maps any other
 * raw text first (the phone turns a blocked network into a permission hint).
 * An unpaired link whose reason has no sentence of its own shows the generic
 * "pairing did not finish", with the raw text as `detail`.
 */
export function bridgeStatusError(
	status: { lastError?: string; lastErrorCode?: string; paired?: boolean },
	describe: (raw: string) => string = (raw) => raw,
): { text: string; detail?: string } | undefined {
	const raw = status.lastError;
	if (!raw) return undefined;
	const known = bridgeStatusErrorMessage(status);
	if (known) return { text: known };
	const described = describe(raw);
	if (described !== raw || status.paired) return { text: described };
	return { text: i18n.t("mobile:bridgeErrors.pairingEnded"), detail: raw };
}

export function bridgeErrorMessage(error: unknown): string | undefined {
	return (
		codeMessage(error) ??
		relayCloseMessage(error == null ? undefined : errorText(error))
	);
}

/** Localize a paired Vault error while preserving its IPC code and details. */
export async function withBridgeErrorMessage<T>(
	request: Promise<T>,
): Promise<T> {
	try {
		return await request;
	} catch (error) {
		const message = bridgeErrorMessage(error);
		if (message === undefined) throw error;
		throw Object.assign(new Error(message, { cause: error }), {
			code: errorCode(error),
			details: (error as { details?: unknown }).details,
		});
	}
}
