import i18n from "@/i18n";
import { errorCode } from "@/lib/core/error";

/**
 * Operation ids for the paired-desktop RPCs that change data and must not run
 * twice: `gdrive_import`, `paper_import_local_pdf` and `agent_run_once`.
 *
 * When the link drops before the desktop answers, the call fails with
 * `bridge_outcome_unknown`: the desktop may already have imported the file or
 * started the run. The id of that attempt is kept under the caller's key, so
 * a retry of the same operation sends the same id and the desktop answers it
 * with the first result instead of running again (it keeps results for ten
 * minutes, and the id is kept no longer here). A success or a definite error
 * from the desktop forgets the id. A retry that never reached the desktop
 * (`NOT_DELIVERED_CODES`) leaves it as it is, time included: the first attempt
 * may still have run there, so the next retry must send the same id.
 *
 * The caller may keep a note with the id (what it needs to tell later whether
 * the attempt reached the desktop). Ids and notes live here, at module level,
 * so a page that unmounts and mounts again still finds them.
 *
 * `unknownOutcomes` lives in memory only: when the App restarts, the kept ids
 * are gone and a retry of the same operation sends a new id, so the desktop
 * treats it as a new call. Refresh before retrying after a restart.
 */
const OUTCOME_UNKNOWN = "bridge_outcome_unknown";
/**
 * Codes of a call that never reached the desktop, so it ran nothing there:
 * - `bridge_not_sent`: no link, the link was offline, or the session ended
 *   while the call waited for the desktop to sign the device in;
 * - `auth_timeout`: an older native client's code for that last case;
 * - `requests_busy`: too many calls were already waiting for the desktop;
 * - `bridge_operations_busy`: the desktop is still running too many of this
 *   device's operations and refused this one before running it;
 * - `unauthorized`: the device is not paired, or the desktop refused it
 *   before running anything.
 */
export const NOT_DELIVERED_CODES: readonly string[] = [
	"bridge_not_sent",
	"auth_timeout",
	"requests_busy",
	"bridge_operations_busy",
	"unauthorized",
];
const MAX_KEPT = 64;
/** The desktop keeps an operation's result this long; a kept id no longer. */
const KEEP_MS = 10 * 60 * 1000;
type KeptOperation = { id: string; at: number; note?: unknown };
const unknownOutcomes = new Map<string, KeptOperation>();

/** The id kept for `key`, unless it outlived the desktop's copy of the result. */
function keptOperation(key: string): KeptOperation | undefined {
	const kept = unknownOutcomes.get(key);
	if (kept && Date.now() - kept.at >= KEEP_MS) {
		unknownOutcomes.delete(key);
		return undefined;
	}
	return kept;
}

/**
 * Forgets the ids kept under keys that start with `prefix`, once a refresh
 * showed how those attempts ended: sending again is then a new operation.
 */
export function forgetOperationIds(prefix: string): void {
	for (const key of [...unknownOutcomes.keys()]) {
		if (key.startsWith(prefix)) unknownOutcomes.delete(key);
	}
}

/** Forgets the id kept under exactly `key`. */
export function forgetOperationId(key: string): void {
	unknownOutcomes.delete(key);
}

/** Whether a retry under `key` would send a kept id. */
export function hasKeptOperation(key: string): boolean {
	return keptOperation(key) !== undefined;
}

/** The notes kept with the ids under keys that start with `prefix`. */
export function keptOperationNotes(prefix: string): [string, unknown][] {
	const notes: [string, unknown][] = [];
	for (const key of [...unknownOutcomes.keys()]) {
		if (!key.startsWith(prefix)) continue;
		const kept = keptOperation(key);
		if (kept) notes.push([key, kept.note]);
	}
	return notes;
}

/**
 * The SHA-256 of `bytes` in hex, for an operation key that names a file's
 * content. Undefined without `crypto.subtle`, which only a secure context has
 * (an Android debug build served from a LAN address is not one): the caller
 * then keys by name and size alone instead of failing the import.
 */
export async function contentDigest(
	bytes: Uint8Array,
): Promise<string | undefined> {
	const subtle = globalThis.crypto?.subtle;
	if (!subtle) return undefined;
	const digest = new Uint8Array(
		await subtle.digest("SHA-256", bytes as Uint8Array<ArrayBuffer>),
	);
	return Array.from(digest, (byte) => byte.toString(16).padStart(2, "0")).join(
		"",
	);
}

/**
 * A new operation id: a random RFC 4122 version 4 UUID. `crypto.randomUUID`,
 * like `crypto.subtle`, exists only in a secure context (an Android debug
 * build served from a LAN address is not one); `getRandomValues` exists in
 * every context, so the id is built from it there instead of failing the
 * import.
 */
export function newOperationId(): string {
	const random = globalThis.crypto;
	if (typeof random?.randomUUID === "function") return random.randomUUID();
	const bytes = new Uint8Array(16);
	if (typeof random?.getRandomValues === "function")
		random.getRandomValues(bytes);
	else {
		// No Web Crypto at all (DD3R-S2). The id only tells one device's
		// operations apart on its desktop, so Math.random is enough here and
		// the import still runs instead of failing with a raw TypeError.
		for (let i = 0; i < bytes.length; i++)
			bytes[i] = Math.floor(Math.random() * 256);
	}
	bytes[6] = (bytes[6] & 0x0f) | 0x40; // version 4
	bytes[8] = (bytes[8] & 0x3f) | 0x80; // RFC 4122 variant
	const hex = Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0"));
	return [
		hex.slice(0, 4),
		hex.slice(4, 6),
		hex.slice(6, 8),
		hex.slice(8, 10),
		hex.slice(10, 16),
	]
		.map((part) => part.join(""))
		.join("-");
}

/** The call never reached the desktop (see `NOT_DELIVERED_CODES`). */
export function isNotDelivered(error: unknown): boolean {
	const code = errorCode(error);
	return code !== undefined && NOT_DELIVERED_CODES.includes(code);
}

export function isOutcomeUnknown(error: unknown): boolean {
	return errorCode(error) === OUTCOME_UNKNOWN;
}

/** The "result unknown, refresh before retrying" notice, for that error only. */
export function outcomeUnknownMessage(error: unknown): string | undefined {
	return isOutcomeUnknown(error)
		? i18n.t("mobile:bridgeErrors.outcomeUnknown")
		: undefined;
}

/**
 * Runs `call` with the operation id for `key`, reusing an unresolved one.
 * `note` is kept with a new id whose outcome is unknown (an id already kept
 * keeps its first note).
 */
export async function withOperationId<T>(
	key: string,
	call: (operationId: string) => Promise<T>,
	note?: unknown,
): Promise<T> {
	const kept = keptOperation(key);
	const operationId = kept?.id ?? newOperationId();
	// The desktop's ten minutes run from when it got the call, not from when
	// the call failed: a long call must not keep its id past that copy.
	const startedAt = Date.now();
	try {
		const result = await call(operationId);
		unknownOutcomes.delete(key);
		return result;
	} catch (error) {
		// Not sent: a kept id stays as it was, so a later retry still sends it.
		if (isNotDelivered(error)) throw error;
		unknownOutcomes.delete(key);
		if (isOutcomeUnknown(error)) {
			unknownOutcomes.set(key, {
				id: operationId,
				at: kept?.at ?? startedAt,
				note: kept ? kept.note : note,
			});
			if (unknownOutcomes.size > MAX_KEPT) {
				const oldest = unknownOutcomes.keys().next().value;
				if (oldest !== undefined) unknownOutcomes.delete(oldest);
			}
		}
		throw error;
	}
}
