/**
 * Per-path document native windows.
 *
 * Opening a window is not the same as the target holding the document.
 * `doc_window_open` returns when the webview is built or an existing window
 * is focused. The source then asks that window, by label, to accept only
 * after its content is loaded.
 */

import { emitTo, listen, type UnlistenFn } from "@tauri-apps/api/event";
import i18n from "@/i18n";
import { commands } from "@/lib/core/bindings";
import { errorText } from "@/lib/core/error";
import { logger } from "@/lib/core/logger";
import { notifyError } from "@/lib/core/notify";
import { isTauri } from "@/lib/core/tauri";
import { getVaultPath } from "@/lib/vault/store";

/** Same width as Rust `doc_window_label` (`doc-` + first 16 sha256 hex chars). */
const DOC_LABEL_HEX = 16;

export const DOC_MOVE_REQUEST_EVENT = "doc-window:move-request";
export const DOC_MOVE_RESULT_EVENT = "doc-window:move-result";
/**
 * Source → target, after the source really removed the moved views. Only
 * then does the target open what came along with the body (the 对照 pane),
 * so a move that fails after accept never leaves the pane open twice.
 */
export const DOC_MOVE_COMMIT_EVENT = "doc-window:move-commit";
/** Source keeps its view when the target has not answered by this time. */
export const DOC_MOVE_ACCEPT_TIMEOUT_MS = 8_000;
const DOC_MOVE_RETRY_MS = 200;
const DOC_MOVE_DECISION_POLL_MS = 50;

export type DocMoveRequest = {
	requestId: string;
	/** Path the target must already be showing. A mismatch is ignored. */
	path: string;
	sourceLabel: string;
	/**
	 * The source plans to move the paper body together with its 对照 pane.
	 * Informational only: the target opens the pane when the commit arrives,
	 * using the commit's own flag. Absent from older windows, meaning false.
	 */
	withTranslation?: boolean;
};

export type DocMoveRefusal = "unsaved" | "load";

export type DocMoveResult = {
	requestId: string;
	outcome: "accept" | "refuse";
	reason?: DocMoveRefusal;
};

/**
 * Sent by the source after it removed the moved views. `withTranslation` is
 * what really left: false when the 对照 pane was closed while the source
 * waited for the answer, so the target does not open it either.
 */
export type DocMoveCommit = {
	requestId: string;
	withTranslation: boolean;
};

export type DocMoveAccept =
	| { status: "accept" }
	| { status: "refuse"; reason: DocMoveRefusal }
	| { status: "timeout" };

/** What the document window can say about the path it was opened with. */
export type DocMoveHold = {
	unsaved: boolean;
	ready: boolean;
	/** Content for this path is loaded. A created-but-empty window is not. */
	loaded: boolean;
	failed: boolean;
};

export type DocMoveDecision =
	| { outcome: "accept" }
	| { outcome: "refuse"; reason: DocMoveRefusal };

/**
 * `doc-` + SHA-256(path UTF-8) first 16 hex chars.
 * Must match `doc_window_label` in `window/commands.rs`.
 */
export async function docWindowLabel(path: string): Promise<string> {
	const bytes = new TextEncoder().encode(path);
	const digest = await crypto.subtle.digest("SHA-256", bytes);
	const hex = Array.from(new Uint8Array(digest), (byte) =>
		byte.toString(16).padStart(2, "0"),
	).join("");
	return `doc-${hex.slice(0, DOC_LABEL_HEX)}`;
}

/**
 * Open or focus a document window for `path`.
 * Returns false when the desktop command fails. Callers must leave the
 * source view in place; a true result only means the webview exists.
 * An existing window is focused and keeps its current mode.
 */
export async function openDocWindow(
	path: string,
	mode?: string | null,
	opts?: { title?: string | null },
): Promise<boolean> {
	if (!isTauri()) {
		notifyError(i18n.t("app:windows.docDesktopOnly"));
		return false;
	}
	try {
		const fileName = path.split(/[/\\]/).pop() || undefined;
		const res = await commands.docWindowOpen(
			path,
			mode ?? null,
			getVaultPath(),
			opts?.title?.trim() || fileName || i18n.t("app:windows.titleDocument"),
		);
		if (res.status === "error") {
			notifyError(res.error);
			return false;
		}
		return true;
	} catch (error) {
		notifyError(String(error));
		return false;
	}
}

export function readDocWindowParams(): {
	path: string | null;
	mode: string | null;
	vaultPath: string | null;
} {
	try {
		const params = new URLSearchParams(window.location.search);
		return {
			path: params.get("path"),
			mode: params.get("mode"),
			vaultPath: params.get("vault_path"),
		};
	} catch {
		return { path: null, mode: null, vaultPath: null };
	}
}

/**
 * Unsaved draft refuses before a loaded document can accept.
 * Still loading waits. A finished load that has no content refuses.
 * This does not change the target's mode.
 */
export function decideDocMoveHold(hold: DocMoveHold): DocMoveDecision | "wait" {
	if (hold.unsaved) return { outcome: "refuse", reason: "unsaved" };
	if (hold.ready && hold.loaded && !hold.failed) return { outcome: "accept" };
	if (hold.ready) return { outcome: "refuse", reason: "load" };
	return "wait";
}

/**
 * Ask `targetLabel` to take `request.path` and wait for accept or refuse.
 * The request is repeated until an answer or the timeout, because the new
 * webview may not be listening at the moment `doc_window_open` returns.
 * An answer that arrives after the timeout is ignored.
 */
export function requestDocMoveAccept(
	targetLabel: string,
	request: DocMoveRequest,
	timeoutMs = DOC_MOVE_ACCEPT_TIMEOUT_MS,
): Promise<DocMoveAccept> {
	return new Promise((resolve) => {
		let settled = false;
		let unlisten: UnlistenFn | undefined;
		let retry: ReturnType<typeof setInterval> | undefined;
		const timeout = setTimeout(() => finish({ status: "timeout" }), timeoutMs);

		function finish(outcome: DocMoveAccept) {
			if (settled) return;
			settled = true;
			clearTimeout(timeout);
			if (retry) clearInterval(retry);
			retry = undefined;
			unlisten?.();
			unlisten = undefined;
			resolve(outcome);
		}

		const send = () => {
			if (settled) return;
			void emitTo(targetLabel, DOC_MOVE_REQUEST_EVENT, request).catch(() => {});
		};

		void listen<DocMoveResult>(DOC_MOVE_RESULT_EVENT, (event) => {
			const payload = event.payload;
			if (!payload || payload.requestId !== request.requestId) return;
			if (settled) return;
			if (payload.outcome === "accept") {
				finish({ status: "accept" });
				return;
			}
			finish({ status: "refuse", reason: payload.reason ?? "load" });
		})
			.then((stop) => {
				if (settled) {
					stop();
					return;
				}
				unlisten = stop;
				send();
				retry = setInterval(send, DOC_MOVE_RETRY_MS);
			})
			.catch(() => {
				finish({ status: "timeout" });
			});
	});
}

function emitDocMoveResult(
	sourceLabel: string,
	result: DocMoveResult,
): Promise<void> {
	// The source repeats its request until it hears an answer, so a lost
	// answer only costs a retry.
	return emitTo(sourceLabel, DOC_MOVE_RESULT_EVENT, result).catch((error) => {
		logger.debug("doc move target: sending the answer failed", {
			error: errorText(error),
		});
	});
}

function waitUntilDocMoveDecision(
	readHold: () => DocMoveHold,
	isCancelled: () => boolean,
): Promise<DocMoveDecision | null> {
	const deadline = Date.now() + DOC_MOVE_ACCEPT_TIMEOUT_MS;
	return new Promise((resolve) => {
		const tick = () => {
			if (isCancelled()) {
				resolve(null);
				return;
			}
			const decision = decideDocMoveHold(readHold());
			if (decision !== "wait") {
				resolve(decision);
				return;
			}
			// The source ignores a late accept. Stop polling instead of waiting
			// forever when this window's load never settles.
			if (Date.now() >= deadline) {
				resolve({ outcome: "refuse", reason: "load" });
				return;
			}
			setTimeout(tick, DOC_MOVE_DECISION_POLL_MS);
		};
		tick();
	});
}

/**
 * Source → target: the moved views are gone from the source. Sent once, after
 * the source committed; the target is already listening because it accepted.
 * A lost commit only means the target does not open the 对照 pane.
 */
export function emitDocMoveCommit(
	targetLabel: string,
	commit: DocMoveCommit,
): Promise<void> {
	return emitTo(targetLabel, DOC_MOVE_COMMIT_EVENT, commit).catch(() => {});
}

/**
 * Listen for move requests aimed at this document window.
 * A different path is ignored. An already-loaded clean document accepts
 * without any mode change.
 *
 * Accepting does not open anything. `onCommit` runs once per accepted
 * request, and only when the source reports that it really removed the
 * moved views; that is when the window opens what came along with the body
 * (the 对照 pane). A move that times out, fails to flush, or finds its view
 * closed never commits, so the pane is never open in both windows. Call the
 * returned function to stop listening.
 */
export function startDocMoveTarget(
	path: string,
	readHold: () => DocMoveHold,
	onCommit?: (commit: DocMoveCommit) => void,
): () => void {
	let disposed = false;
	const unlisteners: UnlistenFn[] = [];
	const outcomes = new Map<string, DocMoveDecision>();
	const pending = new Set<string>();
	const committed = new Set<string>();

	const keep = (stop: UnlistenFn) => {
		if (disposed) stop();
		else unlisteners.push(stop);
	};

	const onRequest = (event: { payload: DocMoveRequest }) => {
		const request = event.payload;
		if (disposed || !request || request.path !== path) return;
		const cached = outcomes.get(request.requestId);
		if (cached) {
			void emitDocMoveResult(request.sourceLabel, {
				requestId: request.requestId,
				...cached,
			});
			return;
		}
		if (pending.has(request.requestId)) return;
		pending.add(request.requestId);
		void waitUntilDocMoveDecision(readHold, () => disposed).then((decision) => {
			pending.delete(request.requestId);
			if (!decision || disposed) return;
			outcomes.set(request.requestId, decision);
			void emitDocMoveResult(request.sourceLabel, {
				requestId: request.requestId,
				...decision,
			});
		});
	};

	// The commit listener is registered first, and requests are heard only
	// after it is in place: an accept can then never go out while a commit
	// could still be lost. The source repeats its request until answered,
	// so the short delay costs nothing.
	void listen<DocMoveCommit>(DOC_MOVE_COMMIT_EVENT, (event) => {
		const commit = event.payload;
		if (disposed || !commit) return;
		// Only a request this window accepted can commit here, and only once.
		if (outcomes.get(commit.requestId)?.outcome !== "accept") return;
		if (committed.has(commit.requestId)) return;
		committed.add(commit.requestId);
		onCommit?.(commit);
	})
		.then((stop) => {
			keep(stop);
			if (disposed) return;
			return listen<DocMoveRequest>(DOC_MOVE_REQUEST_EVENT, onRequest).then(
				keep,
			);
		})
		.catch((error) => {
			// Either listener failed to register: this window cannot take moves.
			logger.debug("doc move target: listen failed", {
				error: errorText(error),
			});
		});

	return () => {
		disposed = true;
		for (const stop of unlisteners.splice(0)) stop();
	};
}
