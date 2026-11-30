/**
 * One toast per disconnect for bridge-backed PDF loads (marks, annotations).
 *
 * Each viewer mount, tab switch and window focus re-runs these loads; with the
 * computer gone every run failed and toasted again ("The paired Vault is
 * unavailable" every few seconds). A link failure is shown once per load kind
 * until the bridge reports a reconnect, with a localized reason and a
 * reconnect action. Anything else (local Vault, real file errors) is left to
 * the caller's normal toast.
 */
import i18n from "@/i18n";
import { listenBridgeStatus } from "@/lib/bridge/client";
import {
	isBridgeVaultPath,
	requestBridgeVault,
} from "@/lib/bridge/vault-scope";
import { errorCode, errorText } from "@/lib/core/error";
import { notifyError } from "@/lib/core/notify";

const LINK_ERROR_CODES = new Set(["bridge_unavailable"]);

/** Bridge transport failures: no paired Vault, relay I/O, host offline. */
const LINK_ERROR_RE =
	/paired vault is unavailable|relay (read|write|closed)|host offline|connection (timed out|closed|refused|reset|aborted)|timed out/i;

export function isBridgeLinkError(error: unknown): boolean {
	const code = errorCode(error);
	if (code && LINK_ERROR_CODES.has(code)) return true;
	return LINK_ERROR_RE.test(errorText(error));
}

const shown = new Set<string>();
let watching = false;

function watchReconnect(): void {
	if (watching) return;
	watching = true;
	void listenBridgeStatus((status) => {
		if (status.connected) shown.clear();
	}).catch(() => {
		watching = false;
	});
}

/**
 * Toast a bridge link failure for `key` at most once per disconnect.
 * Returns false (nothing shown) when the path is not a paired Vault path or
 * the error is not a link failure, so the caller keeps its own toast.
 */
export function notifyBridgeLoadFailure(
	key: string,
	title: string,
	error: unknown,
	path: string | null | undefined,
): boolean {
	if (!isBridgeVaultPath(path) || !isBridgeLinkError(error)) return false;
	watchReconnect();
	if (shown.has(key)) return true;
	shown.add(key);
	notifyError(title, {
		id: `bridge-load-${key}`,
		description: i18n.t("viewer:pdf.bridgeUnavailable"),
		action: {
			label: i18n.t("viewer:pdf.connectComputer"),
			onClick: requestBridgeVault,
			uiAction: "pdf.bridge.connect",
		},
	});
	return true;
}

/** Test hook: forget shown notices and the reconnect listener. */
export function resetBridgeLoadNotices(): void {
	shown.clear();
	watching = false;
}
