/**
 * Window-move helpers for documents and feature views.
 *
 * A document move is Prepare → Open → Accept → Commit. The clicked view stays
 * until the target window says its content is loaded. Commit removes only
 * that view id and must not call `closeTab` (that would also close NOTES).
 * The source window stays usable while it waits; there is no blocking overlay.
 */

import i18n from "@/i18n";
import { errorText } from "@/lib/core/error";
import { notifyError } from "@/lib/core/notify";
import { removeTabAnnotations } from "@/lib/pdf/annotations-store";
import { clearLayoutDocumentResult } from "@/lib/pdf/layout/store";
import { cancelPdfNavigationForTab } from "@/lib/pdf/pending-pdf-page";
import { unregisterScrollSyncPairsFor } from "@/lib/pdf/scroll-sync";
import {
	docWindowLabel,
	emitDocMoveCommit,
	openDocWindow,
	requestDocMoveAccept,
} from "@/lib/shell/doc-window";
import {
	canMoveDocViewToWindow,
	planDocMove,
} from "@/lib/shell/doc-window-tabs";
import { releaseTranslationPane } from "@/lib/shell/doc-window-translation";
import {
	type FeatureViewType,
	openFeatureWindow,
} from "@/lib/shell/feature-window";
import { dockHandle } from "@/lib/workspace/dock-registry";
import { currentWindowLabel, getTabs, setTabs } from "@/lib/workspace/store";
import { tabsAfterMovedView } from "@/lib/workspace/tabs/model";
import { revokeTabMediaSources } from "@/lib/workspace/tabs/resources";
import { markdownEditorFor } from "@/lib/workspace/viewer/markdown-editor-registry";

/** Move (or open) a feature view in its singleton native window. */
export async function moveFeatureToWindow(
	view: FeatureViewType,
): Promise<void> {
	await openFeatureWindow(view);
}

type PreparedDocMove = {
	sourceLabel: string;
	viewId: string;
	path: string;
	mode: string;
	title: string | null;
	/** Views that leave this window: the clicked one, plus its 对照 pane. */
	viewIds: string[];
	withTranslation: boolean;
};

/**
 * Prepare: the source window label and the clicked view.
 * The path is only for the target window's identity (its label is the path hash).
 * Library, Trash, and Zen stay here. Plaza may move. A 对照 pane does not
 * move on its own: it shares the body's path, so a target already showing
 * the body would accept and the pane would vanish without being reopened.
 * It moves only with its body.
 */
function prepareDocMove(viewId: string): PreparedDocMove | null {
	const tabs = getTabs();
	const tab = tabs.find((candidate) => candidate.id === viewId);
	if (!tab) return null;
	if (!tab.path.trim()) return null;
	if (!canMoveDocViewToWindow(tab)) return null;
	const plan = planDocMove(tabs, viewId);
	return {
		sourceLabel: currentWindowLabel(),
		viewId,
		path: tab.path,
		mode: tab.mode,
		title: tab.title ?? null,
		viewIds: plan.viewIds,
		withTranslation: plan.withTranslation,
	};
}

/**
 * Markdown source mode of this view only. Plate, CodeMirror, and Excalidraw
 * do not get a save gate here. Failure leaves the view open; the save path
 * already reports the error.
 */
async function flushMovedViewSource(viewId: string): Promise<boolean> {
	const handle = markdownEditorFor(viewId);
	if (!handle?.hasPendingSource()) return true;
	try {
		return await handle.flushSource();
	} catch {
		return false;
	}
}

/**
 * Commit: delete this one view from the tab store, then drop its dock panel.
 * NOTES is a different id and stays. `closeTab` is intentionally not used.
 */
function commitMovedDocView(viewId: string): void {
	const removed = getTabs().find((tab) => tab.id === viewId) ?? null;
	setTabs((prev) => tabsAfterMovedView(prev, viewId));
	if (removed) revokeTabMediaSources(removed);
	if (removed?.pane === "translation") {
		// Scroll pair, layout result, navigation, and annotations of the pane.
		releaseTranslationPane(viewId);
	} else {
		// The body's scroll pair would otherwise outlive it in this window.
		unregisterScrollSyncPairsFor(viewId);
		// Its layout result is keyed by this view id, which no later view in
		// this window reuses (a reopen gets a fresh id), so it is not a cache.
		clearLayoutDocumentResult(viewId);
		cancelPdfNavigationForTab(viewId);
		removeTabAnnotations([viewId]);
	}
	dockHandle()?.removePanel(viewId);
}

function notifyMoveKept(reason: "unsaved" | "load" | "timeout"): void {
	notifyError(
		i18n.t(
			reason === "unsaved"
				? "app:windows.moveUnsaved"
				: "app:windows.moveFailed",
		),
	);
}

/**
 * Move the clicked view into the document window for its path.
 * `viewId` is the dock panel that was clicked, not “the canonical tab for this path”.
 */
export async function moveDocToWindow(viewId: string): Promise<void> {
	const prepared = prepareDocMove(viewId);
	if (!prepared) return;

	const opened = await openDocWindow(prepared.path, prepared.mode, {
		title: prepared.title,
	});
	if (!opened) return;

	let outcome: Awaited<ReturnType<typeof requestDocMoveAccept>>;
	let targetLabel: string;
	const requestId = moveRequestId();
	try {
		targetLabel = await docWindowLabel(prepared.path);
		outcome = await requestDocMoveAccept(targetLabel, {
			requestId,
			path: prepared.path,
			sourceLabel: prepared.sourceLabel,
			withTranslation: prepared.withTranslation,
		});
	} catch (error) {
		notifyError(errorText(error));
		return;
	}
	if (outcome.status !== "accept") {
		notifyMoveKept(outcome.status === "timeout" ? "timeout" : outcome.reason);
		return;
	}

	const flushed = await flushMovedViewSource(prepared.viewId);
	if (!flushed) return;

	const current = getTabs().find((tab) => tab.id === prepared.viewId);
	if (!current || current.path !== prepared.path) return;
	// The 对照 pane leaves with its body; if it was closed meanwhile, only
	// the body goes.
	let paneLeft = false;
	for (const id of prepared.viewIds) {
		if (!getTabs().some((tab) => tab.id === id)) continue;
		commitMovedDocView(id);
		if (id !== prepared.viewId) paneLeft = true;
	}
	// The target opens the 对照 pane only now, after the views really left
	// this window. A timeout, failed flush, or closed view returns above
	// without a commit, so the pane is never open in both windows.
	void emitDocMoveCommit(targetLabel, {
		requestId,
		withTranslation: prepared.withTranslation && paneLeft,
	});
}

function moveRequestId(): string {
	const randomUUID = globalThis.crypto?.randomUUID?.bind(globalThis.crypto);
	if (randomUUID) return randomUUID();
	return `move-${Date.now().toString(16)}-${Math.random().toString(16).slice(2)}`;
}
