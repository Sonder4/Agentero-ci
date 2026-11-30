/**
 * 对照 pane resources inside a document window.
 *
 * The main window opens and closes the pane through its dock actions; a
 * document window has no dock, so it seeds and releases the pane with these.
 */

import { removeTabAnnotations } from "@/lib/pdf/annotations-store";
import {
	buildLayoutDocumentResult,
	getLayoutDocumentResult,
	mergeCaptionsIntoHosts,
	setLayoutDocumentResult,
} from "@/lib/pdf/layout";
import { readLayoutSidecar } from "@/lib/pdf/layout/io";
import { clearLayoutDocumentResult } from "@/lib/pdf/layout/store";
import { cancelPdfNavigationForTab } from "@/lib/pdf/pending-pdf-page";
import { unregisterScrollSyncPairsFor } from "@/lib/pdf/scroll-sync";

/**
 * Give a new 对照 pane the body's layout result, as the main window does, so
 * the pane neither re-reads the sidecar nor re-runs layout analysis. Falls
 * back to the sidecar when the body has not stored its result yet.
 *
 * The sidecar read is async. `isCurrent` is asked after it resolves; when the
 * pane was closed (or closed and reopened) meanwhile, the result is dropped
 * instead of leaving a layout entry for a pane that no longer exists.
 */
export function seedTranslationLayout(
	bodyId: string,
	paneId: string,
	paperAbsPath: string,
	isCurrent: () => boolean,
): Promise<void> {
	const sourceLayout = getLayoutDocumentResult(bodyId);
	if (sourceLayout) {
		setLayoutDocumentResult({ ...sourceLayout, documentId: paneId });
		return Promise.resolve();
	}
	return (async () => {
		const sidecar = await readLayoutSidecar(paperAbsPath).catch(() => null);
		if (!sidecar || !isCurrent() || getLayoutDocumentResult(paneId)) return;
		setLayoutDocumentResult(
			buildLayoutDocumentResult(
				paneId,
				mergeCaptionsIntoHosts([...sidecar.regions]),
				sidecar.regions,
			),
		);
	})();
}

/**
 * Release everything the 对照 pane held. Scroll pairs are removed by the
 * pane's id, not by a saved group id: the pane's viewer registers the pair
 * again when it mounts, which replaces any group id the opener kept.
 */
export function releaseTranslationPane(paneId: string): void {
	unregisterScrollSyncPairsFor(paneId);
	clearLayoutDocumentResult(paneId);
	cancelPdfNavigationForTab(paneId);
	removeTabAnnotations([paneId]);
}
