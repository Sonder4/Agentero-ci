/**
 * The find bar's "select match" button: the active ⌘F hit becomes the text
 * selection and opens the usual selection toolbar, so highlight, chat and
 * the writing magic pen are reachable without a pointer drag, as
 * `agentero ui` flows need. The quote and glyph boxes come from the
 * PDFium search result; everything after the menu opens is the drag path.
 */

import type { useDocumentManagerCapability } from "@embedpdf/plugin-document-manager/react";
import type { ScrollScope } from "@embedpdf/plugin-scroll/react";
import type { SearchDocumentState } from "@embedpdf/plugin-search/react";
import type { useSelectionCapability } from "@embedpdf/plugin-selection/react";
import {
	type Dispatch,
	type RefObject,
	type SetStateAction,
	useCallback,
	useRef,
} from "react";
import {
	anchorFromEmbedSelection,
	pageElByIndex,
	selectionBoundsOnScreen,
} from "@/components/viewer/pdf/coords";
import type { SelectionMenuState } from "@/components/viewer/pdf/types";
import i18n from "@/i18n";
import { publishSelection } from "@/lib/agent/selection-store";
import { logger } from "@/lib/core/logger";
import { notifyError } from "@/lib/core/notify";
import { unionRectsAll } from "@/lib/pdf/selection-appearance";

/** Frames to wait for a match page to mount after scrolling to it. */
const PAGE_MOUNT_FRAMES = 30;

const nextFrame = () =>
	new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));

export function usePdfFindSelection(options: {
	docId: string;
	/** Document the find bar searched; the translation overlay has its own. */
	searchDocumentId: string;
	searchState: SearchDocumentState;
	scroll: ScrollScope | null;
	docCapRef: RefObject<
		ReturnType<typeof useDocumentManagerCapability>["provides"]
	>;
	hostRef: RefObject<HTMLDivElement | null>;
	selectionCap: ReturnType<typeof useSelectionCapability>["provides"];
	setSelectionMenu: Dispatch<SetStateAction<SelectionMenuState | null>>;
	closeFind: () => void;
	paperRelPath: string | null;
	paperAbsPath: string | null;
}): () => void {
	const latest = useRef(options);
	latest.current = options;

	return useCallback(() => {
		void (async () => {
			const {
				docId,
				searchDocumentId,
				searchState,
				scroll,
				docCapRef,
				hostRef,
				selectionCap,
				setSelectionMenu,
				closeFind,
				paperRelPath,
				paperAbsPath,
			} = latest.current;
			const result = searchState.results[searchState.activeResultIndex];
			if (!result || searchDocumentId !== docId) {
				logger.warn("PDF find: no match to select", {
					results: searchState.results.length,
					translated: searchDocumentId !== docId,
				});
				notifyError(i18n.t("viewer:pdf.findNoResults"));
				return;
			}
			const quote = result.context.match.replace(/\s+/g, " ").trim();
			const segmentRects = result.rects.filter(
				(rect) => rect.size.width > 0 && rect.size.height > 0,
			);
			const rect = unionRectsAll(segmentRects);
			const pages = rect
				? [{ pageIndex: result.pageIndex, rect, segmentRects }]
				: [];
			const anchor = anchorFromEmbedSelection(
				pages,
				quote,
				(pageIndex) =>
					docCapRef.current?.getDocument(docId)?.pages[pageIndex]?.size ?? null,
				"selection",
				result.pageIndex,
			);
			let page = pageElByIndex(hostRef.current, result.pageIndex);
			if (!page) {
				scroll?.scrollToPage({
					pageNumber: result.pageIndex + 1,
					behavior: "instant",
				});
				for (let frame = 0; frame < PAGE_MOUNT_FRAMES && !page; frame++) {
					await nextFrame();
					page = pageElByIndex(hostRef.current, result.pageIndex);
				}
			}
			const bounds = anchor
				? selectionBoundsOnScreen(page, anchor.rects)
				: null;
			if (!anchor || !bounds) {
				logger.warn("PDF find: match has no page geometry", {
					page: result.pageIndex + 1,
					mounted: Boolean(page),
				});
				notifyError(i18n.t("viewer:pdf.findSelectFailed"));
				return;
			}
			closeFind();
			selectionCap?.clear(docId);
			setSelectionMenu({
				anchor,
				pages,
				screen: {
					x: (bounds.left + bounds.right) / 2,
					y: bounds.top,
					top: bounds.top,
					bottom: bounds.bottom,
				},
			});
			publishSelection({
				text: quote,
				sourcePath: paperRelPath ?? paperAbsPath ?? "PDF",
				origin: "pdf",
				page: anchor.page,
				rects: anchor.rects,
				paperAbsPath: paperAbsPath ?? undefined,
			});
			logger.info("PDF find: match selected", { page: anchor.page });
		})();
	}, []);
}
