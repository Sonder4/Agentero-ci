import { expect, it } from "vitest";
import {
	COLLAPSED_COLUMN_WIDTH_REM,
	resolveColumnWidths,
} from "@/components/library/library-column-widths";

it("preserves saved widths and leaves other metadata columns at their natural width", () => {
	expect(
		resolveColumnWidths(
			[
				{ key: "title", visible: true, widthRem: 30 },
				{ key: "authors", visible: true },
				{ key: "tags", visible: true, widthRem: 12 },
			],
			80,
			() => 10,
			(col) => col.key === "title",
		),
	).toEqual([30, 10, 12]);
});

it.each([
	[80, 70],
	[25, 20],
])("sizes an unsaved title in a %s-rem viewport to %s rem", (viewport, title) => {
	expect(
		resolveColumnWidths(
			[
				{ key: "title", visible: true },
				{ key: "authors", visible: true },
			],
			viewport,
			(col) => (col.key === "title" ? 20 : 10),
			(col) => col.key === "title",
		),
	).toEqual([title, 10]);
});

it("uses the collapsed strip width and restores the saved width on expansion", () => {
	const authors = { key: "authors" as const, visible: true, widthRem: 18 };
	expect(
		resolveColumnWidths([{ ...authors, collapsed: true }], 80, () => 10),
	).toEqual([COLLAPSED_COLUMN_WIDTH_REM]);
	expect(resolveColumnWidths([authors], 80, () => 10)).toEqual([18]);
});
