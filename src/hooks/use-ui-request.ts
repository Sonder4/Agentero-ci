/**
 * Listen for Host workspace UI requests (`agentero paper open`, `agentero ui …`,
 * `agentero://ui?action=…`).
 *
 * A request addresses the workspace without the Host knowing the frontend's tab
 * registry: switch the active Vault when needed, then dispatch to the same
 * open/close primitives the UI uses.
 */

import { useEffect } from "react";
import { takePendingUiRequest } from "@/lib/cli/api";
import { events, type UiRequestPayload } from "@/lib/core/bindings";
import { errorText } from "@/lib/core/error";
import { notifyError } from "@/lib/core/notify";
import { isTauri } from "@/lib/core/tauri";
import { toSafeDisposer } from "@/lib/core/tauri-events";
import { isDesktopUiAction } from "@/lib/shell/commands/desktop-ui-actions";
import { openLocalVaultPath } from "@/lib/vault/actions";
import { joinVaultPath } from "@/lib/vault/path";
import { vaultStore } from "@/lib/vault/store";
import { getActiveTabId, getTabs } from "@/lib/workspace/store";
import { findCanonicalTab, type SplitDirection } from "@/lib/workspace/tabs";

const SPLIT_DIRECTIONS: readonly SplitDirection[] = [
	"left",
	"right",
	"above",
	"below",
	"within",
];

function normalizeDirection(value: string | null | undefined): SplitDirection {
	const v = value?.trim().toLowerCase();
	return SPLIT_DIRECTIONS.includes(v as SplitDirection)
		? (v as SplitDirection)
		: "right";
}

function normalizeVault(path: string | null | undefined): string {
	return (path ?? "").replace(/[\\/]+$/, "");
}

/** Switch the active Vault when the request targets a different one. */
async function ensureVault(vaultPath: string): Promise<boolean> {
	if (
		normalizeVault(vaultStore.getState().vaultPath) ===
		normalizeVault(vaultPath)
	) {
		return true;
	}
	await openLocalVaultPath(vaultPath);
	return (
		normalizeVault(vaultStore.getState().vaultPath) ===
		normalizeVault(vaultPath)
	);
}

/**
 * Run one UI request in this window. The tablet's settings live in the main
 * window, so they call this directly instead of emitting to "main".
 */
export async function dispatchUiRequest(
	payload: UiRequestPayload,
): Promise<void> {
	const vaultPath = payload.vaultPath?.trim();
	const rel = payload.path?.trim();

	switch (payload.action) {
		case "open-paper": {
			if (!vaultPath || !rel) return;
			if (!(await ensureVault(vaultPath))) return;
			const { openPaper } = await import("@/lib/workspace/actions");
			openPaper(joinVaultPath(vaultPath, rel));
			return;
		}
		case "open-path": {
			if (!vaultPath || !rel) return;
			if (!(await ensureVault(vaultPath))) return;
			const { openVaultRel } = await import("@/lib/workspace/actions");
			openVaultRel(rel);
			return;
		}
		case "close-path": {
			if (!vaultPath || !rel) return;
			// Closing only makes sense inside the active Vault.
			if (
				normalizeVault(vaultStore.getState().vaultPath) !==
				normalizeVault(vaultPath)
			) {
				return;
			}
			const { closeTabsUnderPath } = await import("@/lib/workspace/actions");
			closeTabsUnderPath(joinVaultPath(vaultPath, rel));
			return;
		}
		case "open-window": {
			const view = payload.window?.trim();
			if (view === "settings") {
				const { openSettingsWindow } = await import(
					"@/lib/shell/settings-window"
				);
				openSettingsWindow(payload.section?.trim() || "general");
				return;
			}
			if (view === "agent" || view === "annotations") {
				const { openFeatureWindow } = await import(
					"@/lib/shell/feature-window"
				);
				await openFeatureWindow(view);
			}
			return;
		}
		case "split": {
			if (!vaultPath) return;
			if (!(await ensureVault(vaultPath))) return;
			const { openTab, splitActivePane } = await import(
				"@/lib/workspace/actions"
			);
			// No path → split the active pane (⌘\ semantics).
			if (!rel) {
				splitActivePane();
				return;
			}
			const reference = payload.reference?.trim();
			const referencePath = reference
				? joinVaultPath(vaultPath, reference)
				: "";
			const referencePanelId = reference
				? (findCanonicalTab(getTabs(), referencePath)?.id ?? null)
				: getActiveTabId();
			openTab(joinVaultPath(vaultPath, rel), {
				placement: {
					direction: normalizeDirection(payload.direction),
					referencePanelId,
				},
			});
			return;
		}
	}
}

export function useUiRequest(): void {
	useEffect(() => {
		if (!isTauri()) return;
		let cancelled = false;
		let pending = Promise.resolve();
		const drain = () => {
			pending = pending
				.then(async () => {
					while (!cancelled) {
						const request = await takePendingUiRequest();
						if (!request || cancelled) return;
						try {
							await dispatchUiRequest(request);
						} catch (error) {
							notifyError(errorText(error));
						}
					}
				})
				.catch((error) => {
					if (!cancelled) notifyError(errorText(error));
				});
		};

		// Subscribe first, then drain requests queued before the renderer mounted.
		const subscription = events.uiRequest.listen(({ payload }) => {
			if (!isDesktopUiAction(payload.action)) drain();
		});
		const off = toSafeDisposer(subscription);
		void subscription.then(drain).catch((error) => {
			if (!cancelled) notifyError(errorText(error));
		});

		return () => {
			cancelled = true;
			off();
		};
	}, []);
}
