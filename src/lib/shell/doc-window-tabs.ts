/**
 * Tab lists for moving a paper and its 对照 pane into a document window.
 *
 * The source decides which views leave; the target window keeps its own
 * small tab list (body, plus the comparison pane when open) and publishes
 * it to that window's workspace store so the PDF viewer and scroll sync see
 * the pair the same way they do in the main dock.
 */

import { isZenVirtualPath } from "@/lib/agent/zen-path";
import { isLibraryVirtualPath, isTrashVirtualPath } from "@/lib/paper/api";
import {
	createTranslationSplitPane,
	type DocTab,
	findTranslationPaneForPaper,
} from "@/lib/workspace/tabs";

export type DocMovePlan = {
	/** Views removed from the source window once the target accepts. */
	viewIds: string[];
	/** The target opens the 对照 pane next to the body. */
	withTranslation: boolean;
};

/**
 * Views that may move into a document window. Library, Trash, and Zen stay;
 * Plaza may move. A 对照 pane never moves on its own: it shares the body's
 * path, so a target already showing the body would accept, the source would
 * drop the pane, and the target would not reopen it. It moves with its body.
 */
export function canMoveDocViewToWindow(tab: DocTab | null): boolean {
	if (!tab) return false;
	if (tab.pane === "translation") return false;
	return !(
		tab.kind === "library" ||
		tab.kind === "trash" ||
		tab.kind === "zen" ||
		isLibraryVirtualPath(tab.path) ||
		isTrashVirtualPath(tab.path) ||
		isZenVirtualPath(tab.path)
	);
}

/**
 * Whether a tab's context menu offers “Move to new window”: the views
 * `moveDocToWindow` would actually move, and only when they have a path.
 */
export function canOfferMoveToWindow(tab: DocTab | null): boolean {
	return canMoveDocViewToWindow(tab) && Boolean(tab?.path.trim());
}

/**
 * A paper body takes its 对照 pane along; NOTES stays in the source window.
 * Clicking the pane itself, a split copy, or NOTES moves only that view.
 */
export function planDocMove(
	tabs: readonly DocTab[],
	viewId: string,
): DocMovePlan {
	const view = tabs.find((tab) => tab.id === viewId) ?? null;
	const pane = findTranslationPaneForPaper(tabs, view);
	if (!view || !pane) return { viewIds: [viewId], withTranslation: false };
	return { viewIds: [pane.id, viewId], withTranslation: true };
}

/**
 * The 对照 pane for a document window's body: the one already open, or a new
 * one. Null when the body is not a paper body.
 */
export function docWindowTranslationPane(
	body: DocTab | null,
	current: DocTab | null,
): DocTab | null {
	if (current) return current;
	if (
		body?.kind !== "paper" ||
		body.pane === "split" ||
		body.pane === "translation"
	) {
		return null;
	}
	return createTranslationSplitPane(body);
}

/** Tab list a document window publishes: body first, then its 对照 pane. */
export function docWindowTabList(
	body: DocTab | null,
	translation: DocTab | null,
): DocTab[] {
	if (!body) return [];
	return translation ? [body, translation] : [body];
}
