import type { LibraryColumnPref } from "@/lib/settings";

export const MIN_COLUMN_WIDTH_REM = 5;
export const MAX_COLUMN_WIDTH_REM = 120;
/** A collapsed column keeps only a strip wide enough for its expand toggle. */
export const COLLAPSED_COLUMN_WIDTH_REM = 2;
export const clampColumnWidth = (width: number) =>
	Math.min(MAX_COLUMN_WIDTH_REM, Math.max(MIN_COLUMN_WIDTH_REM, width));

/**
 * Explicit widths keep table-layout:fixed from redistributing saved widths.
 * Columns without a saved width take their natural width; the first flex
 * column (title) absorbs the rest of the viewport, so wide windows widen the
 * title instead of spreading the metadata columns apart.
 */
export function resolveColumnWidths(
	columns: LibraryColumnPref[],
	viewportRem: number,
	naturalWidth: (column: LibraryColumnPref) => number,
	isFlex: (column: LibraryColumnPref) => boolean = () => false,
): number[] {
	const widths = columns.map((col) =>
		col.collapsed
			? COLLAPSED_COLUMN_WIDTH_REM
			: (col.widthRem ?? naturalWidth(col)),
	);
	const flex = columns.findIndex(
		(col) => !col.collapsed && col.widthRem === undefined && isFlex(col),
	);
	if (flex < 0) return widths;
	const others = widths.reduce(
		(sum, width, index) => (index === flex ? sum : sum + width),
		0,
	);
	widths[flex] = Math.max(widths[flex], viewportRem - others);
	return widths;
}
