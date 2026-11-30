/**
 * Pure selection logic for the Zotero migration picker. Kept out of the
 * dialog so the "only visible, checked rows migrate" rule (F3, #33) has a
 * permanent unit test that does not need Tauri or a rendered dialog.
 */
import type { ZoteroCollectionInfo, ZoteroItemInfo } from "@/lib/core/bindings";

/** `"all"`, `0` (the unfiled bucket) or a Zotero collectionID. */
export type ZoteroCollectionFilter = number | "all";

export type ZoteroScanLike = {
	collections: ZoteroCollectionInfo[];
	items: ZoteroItemInfo[];
};

export type ZoteroCollectionIndex = {
	idToPath: Map<number, string>;
	/** Item count per collection, including every descendant folder. */
	inclusive: Map<number, number>;
};

function inFolder(
	item: ZoteroItemInfo,
	path: string,
	idToPath: Map<number, string>,
): boolean {
	const prefix = `${path}/`;
	return item.collections.some((cid) => {
		const p = idToPath.get(cid);
		return p !== undefined && (p === path || p.startsWith(prefix));
	});
}

/**
 * Depth-aware collection index, so picking a parent folder clearly means
 * "this folder and everything inside it".
 */
export function buildZoteroCollectionIndex(
	scan: ZoteroScanLike,
): ZoteroCollectionIndex {
	const idToPath = new Map<number, string>();
	for (const c of scan.collections) idToPath.set(c.id, c.path);
	const inclusive = new Map<number, number>();
	for (const c of scan.collections) {
		const n =
			c.id === 0
				? scan.items.filter((it) => it.collections.length === 0).length
				: scan.items.filter((it) => inFolder(it, c.path, idToPath)).length;
		inclusive.set(c.id, n);
	}
	return { idToPath, inclusive };
}

export function normalizeZoteroQuery(query: string): string {
	return query.trim().toLowerCase();
}

/** Rows visible under the current title search and collection filter. */
export function filterZoteroItems(
	scan: ZoteroScanLike,
	index: ZoteroCollectionIndex,
	query: string,
	collFilter: ZoteroCollectionFilter,
): ZoteroItemInfo[] {
	const q = normalizeZoteroQuery(query);
	const selectedPath =
		typeof collFilter === "number" && collFilter !== 0
			? index.idToPath.get(collFilter)
			: undefined;
	return scan.items.filter((it) => {
		if (q && !it.title.toLowerCase().includes(q)) return false;
		if (collFilter === "all") return true;
		if (collFilter === 0) return it.collections.length === 0;
		// A folder selection includes every descendant folder's papers.
		if (selectedPath !== undefined) {
			return inFolder(it, selectedPath, index.idToPath);
		}
		return it.collections.includes(collFilter);
	});
}

export type ZoteroMigrationSelection = {
	/** Visible and checked: exactly what a migration would import. */
	items: ZoteroItemInfo[];
	/**
	 * `include_items` for the migrate request. `undefined` (import the whole
	 * library) only when no filter is active and every row is checked.
	 */
	includeItems: number[] | undefined;
	allFilteredSelected: boolean;
	/** Selected non-note entries that belong to more than one collection. */
	multiCollectionCount: number;
};

/**
 * Filtering leaves checkbox state intact; only visible, checked rows migrate.
 * Hidden checked rows are never sent.
 */
export function zoteroMigrationSelection(
	scan: ZoteroScanLike,
	filtered: ZoteroItemInfo[],
	selected: ReadonlySet<number>,
	query: string,
	collFilter: ZoteroCollectionFilter,
): ZoteroMigrationSelection {
	const items = filtered.filter((it) => selected.has(it.id));
	const filtersActive =
		normalizeZoteroQuery(query) !== "" || collFilter !== "all";
	return {
		items,
		includeItems:
			!filtersActive && items.length === scan.items.length
				? undefined
				: items.map((it) => it.id),
		allFilteredSelected:
			filtered.length > 0 && items.length === filtered.length,
		multiCollectionCount: items.filter(
			(it) => it.itemType !== "note" && it.collections.length > 1,
		).length,
	};
}

/** "Select all / none" over the visible rows; hidden rows keep their state. */
export function toggleFilteredSelection(
	selected: ReadonlySet<number>,
	filtered: ZoteroItemInfo[],
	allFilteredSelected: boolean,
): Set<number> {
	const next = new Set(selected);
	for (const it of filtered) {
		if (allFilteredSelected) next.delete(it.id);
		else next.add(it.id);
	}
	return next;
}
