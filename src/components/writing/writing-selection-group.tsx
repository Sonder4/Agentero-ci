/**
 * Keeps the source editor and compiled-PDF panes of one writing project from
 * showing text selections at the same time. Each pane announces a live
 * selection; the other pane drops its own selection instead of keeping both
 * highlighted.
 */

import { createContext, useContext } from "react";
import type { TexEditorCursor } from "@/lib/tex/editor-navigation";

type WritingSelectionOrigin = "source" | "pdf" | "clear";
type SelectionListener = (
	origin: WritingSelectionOrigin,
	start?: TexEditorCursor,
) => void;

export type WritingSelectionGroup = {
	announce(origin: WritingSelectionOrigin, start?: TexEditorCursor): void;
	subscribe(listener: SelectionListener): () => void;
	revealSource(): void;
};

export function createWritingSelectionGroup(
	revealSource: () => void,
): WritingSelectionGroup {
	const listeners = new Set<SelectionListener>();
	return {
		revealSource,
		announce(origin, start) {
			for (const listener of [...listeners]) listener(origin, start);
		},
		subscribe(listener) {
			listeners.add(listener);
			return () => {
				listeners.delete(listener);
			};
		},
	};
}

export const WritingSelectionGroupContext =
	createContext<WritingSelectionGroup | null>(null);

export function useWritingSelectionGroup(): WritingSelectionGroup | null {
	return useContext(WritingSelectionGroupContext);
}
