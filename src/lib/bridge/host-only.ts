/**
 * Tablet work the local build cannot do (PDF body parse via liteparse), and
 * layout work on the paired computer's Vault while the link is down. The Host
 * refuses the former with raw text ("runs on the paired desktop host").
 * Callers gate the entry points and map those failures to one friendly,
 * localized notice with a reconnect action.
 */
import i18n from "@/i18n";
import {
	activeBridgeVaultPath,
	requestBridgeVault,
} from "@/lib/bridge/vault-scope";
import { notifyError } from "@/lib/core/notify";
import { isTabletWorkspace, isTauri } from "@/lib/core/tauri";

/** Same predicate as the Agent gate: the Tauri tablet talks to a computer. */
export function isTabletBridgeClient(): boolean {
	return isTabletWorkspace() && isTauri();
}

/** Host stub error for parse work the tablet build cannot run. */
const HOST_ONLY_RE = /runs on the paired desktop host/i;

/**
 * Whether a failed parse / layout job should read "connect your computer"
 * instead of its raw error. Always false off the tablet.
 * - `connected`: latest bridge status (null while unknown). Without a live
 *   link, any failure on the computer's Vault counts; a local Vault keeps its
 *   own error.
 */
export function isTabletHostOnlyFailure(
	error: string | null | undefined,
	connected: boolean | null,
): boolean {
	if (!isTabletBridgeClient()) return false;
	return (
		HOST_ONLY_RE.test(error ?? "") ||
		(activeBridgeVaultPath() !== null && connected !== true)
	);
}

/** Stable id: several jobs failing together collapse into one toast. */
export const TABLET_NEEDS_COMPUTER_TOAST_ID = "tablet-needs-computer";

/** Friendly "connect your computer to parse" toast with a reconnect action. */
export function notifyTabletNeedsComputer(): void {
	notifyError(i18n.t("viewer:pdf.parseNeedsComputer"), {
		id: TABLET_NEEDS_COMPUTER_TOAST_ID,
		action: {
			label: i18n.t("viewer:pdf.connectComputer"),
			onClick: requestBridgeVault,
			uiAction: "pdf.parse.connectComputer",
		},
	});
}
