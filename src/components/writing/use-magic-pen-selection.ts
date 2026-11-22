import { useCallback, useEffect } from "react";
import { useStore } from "zustand";
import type { SelectionMenuState } from "@/components/viewer/pdf/types";
import { magicPenStore, openMagicWheel } from "@/lib/writing/magic-pen";
import {
	currentMagicNotes,
	pdfMagicTarget,
	sendMagicNote,
} from "@/lib/writing/magic-pen-send";

type PageSize = { width: number; height: number };

/**
 * The magic pen on a writing PDF: the selection toolbar's wand opens the
 * wheel, and with the pen tool on every finished selection opens it at
 * once, or sends the note locked on the pen.
 */
export function useMagicPenSelection(options: {
	enabled: boolean;
	selectionMenu: SelectionMenuState | null;
	paperPath: string;
	pdfPath: string | null;
	pageSize: (page: number) => PageSize | null;
	closeSelectionMenu: () => void;
}): (() => void) | undefined {
	const {
		enabled,
		selectionMenu,
		paperPath,
		pdfPath,
		pageSize,
		closeSelectionMenu,
	} = options;
	const tool = useStore(magicPenStore, (state) => state.tool);

	const take = useCallback(
		(menu: SelectionMenuState, direct: boolean) => {
			const quote = (menu.anchor.quote ?? menu.copyText ?? "").trim();
			if (!quote) return;
			const page = menu.anchor.page;
			const target = pdfMagicTarget({
				quote,
				page,
				rects: menu.anchor.rects,
				paperPath,
				pdfPath,
				pageSize: pageSize(page),
			});
			const locked = magicPenStore.getState().locked;
			const note = locked === null ? undefined : currentMagicNotes()[locked];
			if (direct && note) void sendMagicNote(note, target);
			else openMagicWheel({ x: menu.screen.x, y: menu.screen.y, target });
			closeSelectionMenu();
		},
		[paperPath, pdfPath, pageSize, closeSelectionMenu],
	);

	// Tool mode: a finished selection goes to the pen instead of the toolbar.
	useEffect(() => {
		if (enabled && tool && selectionMenu) take(selectionMenu, true);
	}, [enabled, tool, selectionMenu, take]);

	const openFromToolbar = useCallback(() => {
		if (selectionMenu) take(selectionMenu, false);
	}, [selectionMenu, take]);
	return enabled ? openFromToolbar : undefined;
}
