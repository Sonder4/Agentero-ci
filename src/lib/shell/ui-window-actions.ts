/**
 * Right-rail / feature-window opening actions split from `ui-store`.
 *
 * The store must not import `feature-window` (which reads the store back),
 * so these actions live here: ui-window-actions → feature-window → ui-store.
 */

import {
	type FeatureViewType,
	layout,
	openRightTabInRail,
	setLayoutMode,
	uiStore,
} from "@/lib/shell/ui-store";

/** ⌘L — toggle right sidebar (defaults to agent). */
export function toggleChat(): void {
	const { immersiveReading, rightSidebarOpen, rightSidebarTab } =
		uiStore.getState();
	if (immersiveReading) {
		if (rightSidebarOpen && rightSidebarTab === "agent")
			layout()?.setRightCollapsed(true);
		else openRightTab("agent");
		return;
	}
	setLayoutMode("custom");
	if (rightSidebarOpen) {
		layout()?.setRightCollapsed(true);
		return;
	}
	if (rightSidebarTab === "chatgpt") {
		openRightTabInRail("chatgpt");
		return;
	}
	void import("@/lib/shell/feature-window").then(
		async ({ preferFeatureWindow }) => {
			if (await preferFeatureWindow(rightSidebarTab)) return;
			layout()?.setRightCollapsed(false, {
				focusAgent: rightSidebarTab === "agent",
			});
		},
	);
}

/**
 * Open a feature view. If its singleton native window is open, focus that
 * window and do not host a second copy in the main right rail (same policy for
 * Agent and Annotations).
 */
export function openRightTab(tab: FeatureViewType): void {
	if (!uiStore.getState().immersiveReading) setLayoutMode("custom");
	void import("@/lib/shell/feature-window").then(
		async ({ preferFeatureWindow }) => {
			if (await preferFeatureWindow(tab)) return;
			openRightTabInRail(tab);
		},
	);
}
