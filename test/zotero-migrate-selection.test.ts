import { describe, expect, it } from "vitest";

import type { ZoteroCollectionInfo, ZoteroItemInfo } from "@/lib/core/bindings";
import {
	buildZoteroCollectionIndex,
	filterZoteroItems,
	toggleFilteredSelection,
	type ZoteroCollectionFilter,
	type ZoteroScanLike,
	zoteroMigrationSelection,
} from "@/lib/paper/import/zotero-migrate-selection";

// Permanent regression for F3 (#33, fixed in f9475b83f): searching or
// filtering the Zotero migration list used to only hide rows, and clicking
// migrate imported the whole library (258 papers). Only visible, checked rows
// may be sent. Synthetic scan only — no real Zotero library.

const collections: ZoteroCollectionInfo[] = [
	{ id: 0, path: "", itemCount: 0 },
	{ id: 10, path: "AI", itemCount: 0 },
	{ id: 11, path: "AI/NLP", itemCount: 0 },
	{ id: 12, path: "AI/Vision", itemCount: 0 },
	{ id: 20, path: "AIX", itemCount: 0 },
	{ id: 30, path: "Bio", itemCount: 0 },
];

function item(
	id: number,
	title: string,
	cols: number[],
	itemType = "journalArticle",
): ZoteroItemInfo {
	return {
		id,
		title,
		itemType,
		year: 2020,
		hasPdf: true,
		notes: 0,
		collections: cols,
	};
}

/** 258 rows like the tester's library, with a few named papers to filter on. */
function library(): ZoteroScanLike {
	const items: ZoteroItemInfo[] = [
		item(1, "BERT: Pre-training of Deep Bidirectional Transformers", [11]),
		item(2, "Attention Is All You Need", [11, 12]),
		item(3, "Deep Residual Learning", [12]),
		item(4, "Prefix sibling folder paper", [20]),
		item(5, "CRISPR screening", [30]),
		item(6, "Unfiled reading note", [], "note"),
		item(7, "Unfiled preprint", []),
	];
	for (let id = 100; items.length < 258; id++) {
		items.push(item(id, `Filler paper ${id}`, [30]));
	}
	return { collections, items };
}

function pick(
	scan: ZoteroScanLike,
	selected: ReadonlySet<number>,
	query: string,
	collFilter: ZoteroCollectionFilter,
) {
	const index = buildZoteroCollectionIndex(scan);
	const filtered = filterZoteroItems(scan, index, query, collFilter);
	return {
		filtered,
		...zoteroMigrationSelection(scan, filtered, selected, query, collFilter),
	};
}

const allIds = (scan: ZoteroScanLike) => new Set(scan.items.map((i) => i.id));

describe("Zotero migration selection (F3)", () => {
	it("migrates only the one visible checked paper after a title search", () => {
		const scan = library();
		const sel = pick(scan, allIds(scan), "  bert ", "all");
		expect(sel.filtered.map((i) => i.id)).toEqual([1]);
		expect(sel.items.map((i) => i.id)).toEqual([1]);
		expect(sel.includeItems).toEqual([1]);
		expect(sel.allFilteredSelected).toBe(true);
	});

	it("sends nothing when the search has no results", () => {
		const scan = library();
		const sel = pick(scan, allIds(scan), "zzzznoresult9999", "all");
		expect(sel.filtered).toEqual([]);
		expect(sel.items).toEqual([]);
		expect(sel.includeItems).toEqual([]);
		expect(sel.allFilteredSelected).toBe(false);
	});

	it("imports the whole library only with no filter and every row checked", () => {
		const scan = library();
		expect(pick(scan, allIds(scan), "", "all").includeItems).toBeUndefined();
		expect(pick(scan, allIds(scan), "   ", "all").includeItems).toBeUndefined();

		const missingOne = allIds(scan);
		missingOne.delete(5);
		const sel = pick(scan, missingOne, "", "all");
		expect(sel.includeItems).toHaveLength(257);
		expect(sel.includeItems).not.toContain(5);
	});

	it("never sends a hidden checked row", () => {
		const scan = library();
		const sel = pick(scan, new Set([1, 3, 5]), "", 11);
		expect(sel.includeItems).toEqual([1]);
	});

	it("sends an explicit list when a filter covers every checked row", () => {
		// All rows sit in Bio except the AI ones; a filter must still be explicit
		// even if it happens to match the whole selection.
		const scan = library();
		const bio = scan.items
			.filter((i) => i.collections.includes(30))
			.map((i) => i.id);
		const sel = pick(scan, new Set(bio), "", 30);
		expect(sel.includeItems).toEqual(bio);
	});

	it("includes descendant folders but not same-prefix siblings", () => {
		const scan = library();
		const sel = pick(scan, allIds(scan), "", 10);
		expect(sel.items.map((i) => i.id).sort((a, b) => a - b)).toEqual([1, 2, 3]);
		const index = buildZoteroCollectionIndex(scan);
		expect(index.inclusive.get(10)).toBe(3);
		expect(index.inclusive.get(20)).toBe(1);
		expect(index.inclusive.get(0)).toBe(2);
	});

	it("filters the unfiled bucket and combines it with search", () => {
		const scan = library();
		expect(pick(scan, allIds(scan), "", 0).includeItems).toEqual([6, 7]);
		expect(pick(scan, allIds(scan), "preprint", 0).includeItems).toEqual([7]);
	});

	it("counts multi-collection papers among the selection only, skipping notes", () => {
		const scan = library();
		scan.items[5] = item(6, "Unfiled reading note", [11, 12], "note");
		expect(pick(scan, allIds(scan), "", "all").multiCollectionCount).toBe(1);
		expect(pick(scan, new Set([1, 3]), "", "all").multiCollectionCount).toBe(0);
		expect(
			pick(scan, allIds(scan), "residual", "all").multiCollectionCount,
		).toBe(0);
	});

	it("select-all toggles only visible rows and keeps hidden checks", () => {
		const scan = library();
		const start = new Set([5]);
		const before = pick(scan, start, "", 11);
		const on = toggleFilteredSelection(
			start,
			before.filtered,
			before.allFilteredSelected,
		);
		expect([...on].sort((a, b) => a - b)).toEqual([1, 2, 5]);

		const after = pick(scan, on, "", 11);
		expect(after.allFilteredSelected).toBe(true);
		const off = toggleFilteredSelection(on, after.filtered, true);
		expect([...off]).toEqual([5]);
		expect(start).toEqual(new Set([5]));
	});
});
