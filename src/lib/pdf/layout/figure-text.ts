import { LAYOUT_SIDEBAR_MIN_SCORE } from "@/lib/pdf/layout/constants";
import { isFigureLayoutKind } from "@/lib/pdf/layout/labels";
import { bboxCoveredBy } from "@/lib/pdf/layout/merge-captions";
import type {
	LayoutTranslateItem,
	PdfLayoutRegion,
} from "@/lib/pdf/layout/types";

/** Share of a block that must sit inside a box before the box owns it. */
const OWNED_COVERAGE = 0.45;

/** "Figure 2." / "Fig. 3:" / "Table 1" / "图 2" at the start of a block. */
const CAPTION_LEAD =
	/^(?:(?:figure|fig\.?|table|tab\.|algorithm|alg\.)\s*(?:\d|[ivx]+\b)|[图圖表]\s*[\d一二三四五六七八九十])/iu;

/**
 * A figure or table caption. Subpanel labels such as "(a)" that the model reads
 * as plain headers are part of the graphic; the same text detected as a
 * `figure_title` is a caption.
 */
function isCaptionRegion(region: PdfLayoutRegion): boolean {
	if (region.kind === "figure_title") return true;
	if (
		region.captionRole === "figure_main" ||
		region.captionRole === "table_main" ||
		region.captionRole === "algorithm_main"
	)
		return true;
	return CAPTION_LEAD.test((region.text ?? region.title ?? "").trim());
}

type Block = Pick<LayoutTranslateItem, "id" | "pageIndex" | "bbox">;

/**
 * Drop the blocks drawn inside a figure or chart unless the reader opted in.
 * A dropped block is neither sent to a provider, erased from the page nor
 * painted over. Captions stay, even inside the figure box, and so do table
 * cells (`<table>:cell:<n>`).
 *
 * Filtering happens after extraction, so the reflow IR and its cache do not
 * depend on the setting and flipping it needs no rebuild of cached pages.
 *
 * Returns the input array itself when nothing is dropped.
 */
export function excludeFigureText<T extends Block>(
	items: readonly T[],
	regions: readonly PdfLayoutRegion[],
	translateFigureText: boolean,
): T[] {
	if (translateFigureText) return items as T[];
	const figures: PdfLayoutRegion[] = [];
	const captions: PdfLayoutRegion[] = [];
	for (const region of regions) {
		if (!(region.score >= LAYOUT_SIDEBAR_MIN_SCORE)) continue;
		if (isFigureLayoutKind(region.kind)) figures.push(region);
		else if (isCaptionRegion(region)) captions.push(region);
	}
	if (!figures.length) return items as T[];
	const owns = (region: PdfLayoutRegion, item: Block) =>
		region.pageIndex === item.pageIndex &&
		bboxCoveredBy(item.bbox, region.bbox) >= OWNED_COVERAGE;
	const kept = items.filter(
		(item) =>
			item.id.includes(":cell:") ||
			!figures.some((figure) => owns(figure, item)) ||
			captions.some((caption) => caption.id === item.id || owns(caption, item)),
	);
	return kept.length === items.length ? (items as T[]) : kept;
}
