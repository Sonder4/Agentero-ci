/**
 * Multi-selection (Ctrl/Cmd/Shift click), row activation, and the
 * selection-scoped actions (batch delete, cut, paste).
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { isDriveVirtualPath } from "@/lib/google-drive/tree";
import { LIBRARY_VIRTUAL_PATH, TRASH_VIRTUAL_PATH } from "@/lib/paper/api";
import {
	isPlazaVirtualPath,
	type PlazaSource,
	plazaSourceForPath,
} from "@/lib/plaza";
import type { FileNode } from "@/lib/vault";
import { isVirtualTreePath, normalizeTreeSelection } from "../tree-helpers";
import type { TreeCreateDraft, TreeRenameDraft } from "../types";
import {
	isZoteroCollectionReferencePath,
	zoteroCollectionReferenceRelPath,
} from "../zotero-collection-references";

export type RowClickMods = { meta: boolean; ctrl: boolean; shift: boolean };

export type TreeSelection = {
	selected: Set<string>;
	clearSelection: () => void;
	prepareContextSelection: (path: string) => void;
	handleSelectRow: (path: string, mods: RowClickMods) => void;
	orderedSelected: () => string[];
	/** Action target: the whole selection when the row is part of it. */
	pathsForAction: (path: string) => string[];
	runBatchDelete: () => void;
	cutSelected: () => void;
	pasteIntoSelected: () => void;
};

export function useTreeSelection({
	nodes,
	selectedPath,
	selectableOrder,
	byPath,
	createDraft,
	renameDraft,
	onSelectFile,
	onSelectLibrary,
	onSelectTrash,
	onSelectPlazaSource,
	onOpenZoteroCollectionPaper,
	onTogglePath,
	onDeletePath,
	onDeletePaths,
	onCutPaths,
	onPasteInto,
	onSelectionChange,
}: {
	nodes: FileNode[];
	selectedPath: string | null;
	selectableOrder: string[];
	byPath: ReadonlyMap<string, FileNode>;
	createDraft: TreeCreateDraft | null;
	renameDraft?: TreeRenameDraft | null;
	onSelectFile: (node: FileNode) => void;
	onSelectLibrary?: () => void;
	onSelectTrash?: () => void;
	onSelectPlazaSource?: (source: PlazaSource) => void;
	/** Open the real paper behind a read-only Zotero collection reference. */
	onOpenZoteroCollectionPaper?: (relPath: string) => void;
	onTogglePath?: (path: string) => void;
	onDeletePath?: (path: string) => void | Promise<void>;
	onDeletePaths?: (paths: string[]) => void | Promise<void>;
	onCutPaths?: (paths: string[]) => void;
	onPasteInto?: (targetPath: string) => void;
	onSelectionChange?: (count: number, drive: boolean) => void;
}): TreeSelection {
	const [selected, setSelected] = useState<Set<string>>(new Set());
	const [anchor, setAnchor] = useState<string | null>(null);

	const previousLocalNodes = useRef<FileNode[]>([]);

	// Vault file mutations clear the local selection. A Drive folder listing
	// preserves Drive selections whose rows are still present.
	useEffect(() => {
		const local = nodes.filter((node) => !isDriveVirtualPath(node.path));
		const unchanged =
			local.length === previousLocalNodes.current.length &&
			local.every((node, index) => node === previousLocalNodes.current[index]);
		previousLocalNodes.current = local;
		const keep = (path: string) =>
			(isDriveVirtualPath(path) || unchanged) && byPath.has(path);
		setSelected((previous) => {
			const next = [...previous].filter(keep);
			return next.length === previous.size ? previous : new Set(next);
		});
		setAnchor((previous) => (previous && keep(previous) ? previous : null));
	}, [nodes, byPath]);

	const clearSelection = useCallback(() => {
		setSelected(new Set());
		setAnchor(null);
	}, []);

	useEffect(() => {
		onSelectionChange?.(selected.size, [...selected].some(isDriveVirtualPath));
	}, [onSelectionChange, selected]);

	const prepareContextSelection = useCallback(
		(path: string) => {
			if (isVirtualTreePath(path) && !isDriveVirtualPath(path)) {
				clearSelection();
				return;
			}
			if (selected.has(path)) return;
			setSelected(new Set([path]));
			setAnchor(path);
		},
		[clearSelection, selected],
	);

	const openRow = useCallback(
		(path: string) => {
			if (path === LIBRARY_VIRTUAL_PATH) {
				onSelectLibrary?.();
				return;
			}
			if (path === TRASH_VIRTUAL_PATH) {
				onSelectTrash?.();
				return;
			}
			// Plaza paths are virtual: they have no FileNode to fall through to.
			// The root node is a plain folder — it only expands/collapses.
			if (isPlazaVirtualPath(path)) {
				const source = plazaSourceForPath(path);
				if (source) onSelectPlazaSource?.(source);
				else onTogglePath?.(path);
				return;
			}
			if (isZoteroCollectionReferencePath(path)) {
				const paperRel = zoteroCollectionReferenceRelPath(path);
				if (paperRel) onOpenZoteroCollectionPaper?.(paperRel);
				return;
			}
			const node = byPath.get(path);
			if (!node || isDriveVirtualPath(path)) return;
			// Files, paper folders, and org folders (e.g. papers/nlp/pretrain) —
			// parent opens paper / scoped library via onSelectFile.
			onSelectFile(node);
		},
		[
			byPath,
			onSelectFile,
			onSelectLibrary,
			onSelectTrash,
			onSelectPlazaSource,
			onOpenZoteroCollectionPaper,
			onTogglePath,
		],
	);

	const handleSelectRow = useCallback(
		(path: string, mods: RowClickMods) => {
			if (createDraft || renameDraft) return;
			const drive = isDriveVirtualPath(path);
			if (isVirtualTreePath(path) && !drive) {
				clearSelection();
				openRow(path);
				return;
			}
			if (mods.shift && anchor && isDriveVirtualPath(anchor) === drive) {
				const a = selectableOrder.indexOf(anchor);
				const b = selectableOrder.indexOf(path);
				if (a !== -1 && b !== -1) {
					const [lo, hi] = a <= b ? [a, b] : [b, a];
					setSelected(
						new Set(
							normalizeTreeSelection(
								selectableOrder
									.slice(lo, hi + 1)
									.filter(
										(row) =>
											isDriveVirtualPath(row) === drive &&
											(!drive || byPath.get(row)?.kind === "file"),
									),
							),
						),
					);
					return;
				}
			}
			if (
				(mods.meta || mods.ctrl) &&
				(!drive || byPath.get(path)?.kind === "file")
			) {
				setSelected((prev) => {
					const next = new Set(
						[...prev].filter((row) => isDriveVirtualPath(row) === drive),
					);
					// Fold the current open/anchored row into a fresh multi-selection
					// so the count matches the highlighted rows.
					if (
						next.size === 0 &&
						anchor &&
						anchor !== path &&
						isDriveVirtualPath(anchor) === drive &&
						(!drive || byPath.get(anchor)?.kind === "file") &&
						selectableOrder.includes(anchor)
					) {
						next.add(anchor);
					}
					if (next.has(path)) next.delete(path);
					else next.add(path);
					return new Set(normalizeTreeSelection(next));
				});
				setAnchor(path);
				return;
			}
			// Plain click: drop any multi-selection and open the row.
			setSelected(
				new Set(drive && byPath.get(path)?.kind === "file" ? [path] : []),
			);
			setAnchor(path);
			openRow(path);
		},
		[
			anchor,
			byPath,
			clearSelection,
			createDraft,
			renameDraft,
			openRow,
			selectableOrder,
		],
	);

	const orderedSelected = useCallback(() => {
		const visible = selectableOrder.filter((p) => selected.has(p));
		const visibleSet = new Set(visible);
		return normalizeTreeSelection([
			...visible,
			...[...selected].filter((p) => !visibleSet.has(p)),
		]);
	}, [selectableOrder, selected]);

	const pathsForAction = useCallback(
		(path: string): string[] =>
			selected.has(path) && selected.size > 0 ? orderedSelected() : [path],
		[selected, orderedSelected],
	);

	const runBatchDelete = useCallback(() => {
		const paths = orderedSelected();
		if (paths.length === 0 || paths.some(isDriveVirtualPath)) return;
		if (onDeletePaths) void onDeletePaths(paths);
		else if (onDeletePath && paths[0]) void onDeletePath(paths[0]);
	}, [orderedSelected, onDeletePaths, onDeletePath]);

	const cutSelected = useCallback(() => {
		const paths =
			selected.size > 0
				? orderedSelected()
				: selectedPath
					? [selectedPath]
					: [];
		if (paths.length > 0 && !paths.some(isDriveVirtualPath)) {
			onCutPaths?.(paths);
		}
	}, [selected.size, selectedPath, orderedSelected, onCutPaths]);

	const hasDriveSelection = [...selected].some(isDriveVirtualPath);
	const pasteIntoSelected = useCallback(() => {
		if (
			!hasDriveSelection &&
			selectedPath &&
			!isDriveVirtualPath(selectedPath)
		) {
			onPasteInto?.(selectedPath);
		}
	}, [hasDriveSelection, selectedPath, onPasteInto]);

	// Delete / clear the multi-selection via the keyboard.
	useEffect(() => {
		if (selected.size === 0) return;
		const onKey = (e: KeyboardEvent) => {
			const el = e.target as HTMLElement | null;
			if (
				el &&
				(el.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName))
			) {
				return;
			}
			if (e.key === "Escape") {
				clearSelection();
			} else if (
				e.key === "Delete" ||
				(e.key === "Backspace" && (e.metaKey || e.ctrlKey))
			) {
				e.preventDefault();
				runBatchDelete();
			}
		};
		window.addEventListener("keydown", onKey);
		return () => window.removeEventListener("keydown", onKey);
	}, [selected.size, clearSelection, runBatchDelete]);

	return {
		selected,
		clearSelection,
		prepareContextSelection,
		handleSelectRow,
		orderedSelected,
		pathsForAction,
		runBatchDelete,
		cutSelected,
		pasteIntoSelected,
	};
}
