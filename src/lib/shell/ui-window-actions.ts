/**
 * Right-rail / feature-window opening actions split from `ui-store`.
 *
 * The store must not import `feature-window` (which reads the store back),
 * so these actions live here: ui-window-actions → feature-window → ui-store.
 */

import { openChatGptSidebar } from "@/lib/chatgpt/window";
import type { AiSidebarMode } from "@/lib/shell/layout-persist";
import {
	type FeatureViewType,
	layout,
	openRightTabInRail,
	setRightSidebarTab,
	uiStore,
} from "@/lib/shell/ui-store";

/** ⌘L — toggle right sidebar (defaults to agent). */
export function toggleChat(): void {
	const { rightSidebarOpen, rightSidebarTab } = uiStore.getState();
	if (rightSidebarOpen) {
		layout()?.setRightCollapsed(true);
		return;
	}
	if (rightSidebarTab === "chatgpt" || rightSidebarTab === "browser") {
		openRightTabInRail(rightSidebarTab);
		return;
	}
	void import("@/lib/shell/feature-window").then(
		async ({ preferFeatureWindow }) => {
			if (uiStore.getState().rightSidebarTab !== rightSidebarTab) return;
			if (await preferFeatureWindow(rightSidebarTab)) return;
			if (uiStore.getState().rightSidebarTab !== rightSidebarTab) return;
			openRightTabInRail(rightSidebarTab);
		},
	);
}

/** One AI sidebar; changing modes preserves both mounted surfaces. */
export function toggleAiSidebarMode(): void {
	selectAiSidebarMode(
		uiStore.getState().rightSidebarTab === "chatgpt" ? "codex" : "chat",
	);
}

export function selectAiSidebarMode(mode: AiSidebarMode): void {
	if (mode === "chat") void openChatGptSidebar();
	else openRightTab("agent");
}

/**
 * Open a feature view. If its singleton native window is open, focus that
 * window and do not host a second copy in the main right rail (same policy for
 * Agent and Annotations).
 */
export function openRightTab(tab: FeatureViewType): void {
	setRightSidebarTab(tab);
	void import("@/lib/shell/feature-window").then(
		async ({ preferFeatureWindow }) => {
			if (uiStore.getState().rightSidebarTab !== tab) return;
			if (await preferFeatureWindow(tab)) return;
			if (uiStore.getState().rightSidebarTab !== tab) return;
			openRightTabInRail(tab);
		},
	);
}
