/**
 * Raster caps and stable identities shared by every rendered PDF page.
 *
 * The empty collections and the layer style must be module-level singletons:
 * page subtrees are memoized, and a fresh literal per render would defeat the
 * bail-out for every mounted page on every scroll frame.
 */

import type { PdfLinkAnnoObject } from "@embedpdf/models";
import type { CSSProperties } from "react";
import type { PageAnnotationComment } from "@/components/viewer/pdf/types";
import type { PdfLayoutRegion } from "@/lib/pdf/layout";
import type { SelectionPin } from "@/lib/pdf/selection";

/**
 * The TilingLayer is the layer users actually read: tiles cover only the
 * viewport, so letting them rasterize at (near-)native dpr
 * keeps small text sharp on HiDPI screens at a bounded cost. Capped at 2 so
 * 3× displays don't explode per-tile WASM work.
 */
const PDF_TILE_DPR_CAP = 2;

export function pdfTileDpr(): number {
	if (typeof window === "undefined") return 1;
	const dpr = Math.max(window.devicePixelRatio || 1, 1.5);
	return Math.min(dpr, PDF_TILE_DPR_CAP);
}

/** One bounded, full-density bitmap avoids queuing the first text behind
 * both panes' previews. Large sheets and high zoom still need tiling. */
export function fitsOpeningBitmap(
	width: number,
	height: number,
	dpr: number,
): boolean {
	const w = Math.ceil(width * dpr);
	const h = Math.ceil(height * dpr);
	return w > 0 && h > 0 && w <= 4096 && h <= 4096 && w * h <= 3_200_000;
}

/**
 * A page must stay in view this long before glyph extraction is queued.
 * The raster, the tile, `getPageGeometry`, and `getPageTextRects` share one
 * PDFium worker. A fling moves a page through the viewport faster than this,
 * so those pages never join the glyph queue. Pointer entry still arms
 * selection immediately.
 */
export const PDF_WORKER_SETTLE_MS = 180;

export const EMPTY_LAYOUT_REGIONS_BY_PAGE: ReadonlyMap<
	number,
	PdfLayoutRegion[]
> = new Map();

export const EMPTY_PINS: SelectionPin[] = [];

export const EMPTY_COMMENTS: PageAnnotationComment[] = [];

export const EMPTY_CITATION_LINKS: PdfLinkAnnoObject[] = [];

export const PAGE_LAYER_STYLE: CSSProperties = {
	position: "absolute",
	inset: 0,
};
