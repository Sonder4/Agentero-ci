/**
 * The magic pen tool in the writing project toolbar. With it on, finishing a
 * text selection on the PDF opens the wheel. Number keys 1–8 keep one note
 * on the pen so each later selection sends it straight away; the pill shows
 * which, and 0, Escape or its close button releases it. After Papilot's
 * magic pen (MIT, Copyright 2026 Cui Chen).
 */

import { WandSparkles, X } from "lucide-react";
import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { useMagicNotes } from "@/components/writing/magic-pen-wheel";
import { cn } from "@/lib/core/utils";
import {
	lockMagicNote,
	magicPenStore,
	magicSlotForKey,
	magicSlotKey,
	setMagicTool,
} from "@/lib/writing/magic-pen";

function typingIn(target: EventTarget | null): boolean {
	return (
		target instanceof Element &&
		Boolean(
			target.closest(
				"input, textarea, select, [contenteditable=''], [contenteditable='true'], .cm-editor",
			),
		)
	);
}

export function MagicPenTool({ active }: { active: boolean }) {
	const { t } = useTranslation("sidebar");
	const tool = useStore(magicPenStore, (state) => state.tool);
	const locked = useStore(magicPenStore, (state) => state.locked);
	const wheelOpen = useStore(magicPenStore, (state) => state.wheel !== null);
	const notes = useMagicNotes();
	const lockedNote = locked === null ? undefined : notes[locked];
	// While armed the pen takes these keys. The PDF's Vim keys read them off
	// the tool button and yield, so they work right after a selection, when
	// the page rather than a field has the keyboard.
	const armed = active && tool && !wheelOpen;
	const armedKeys = [
		...notes.map((_, index) => magicSlotKey(index)),
		"0",
		...(locked !== null ? ["Escape"] : []),
	].join(" ");

	// A removed note cannot stay on the pen.
	useEffect(() => {
		if (locked !== null && !notes[locked]) lockMagicNote(null);
	}, [locked, notes]);

	useEffect(() => {
		if (!armed) return;
		const onKeyDown = (event: KeyboardEvent) => {
			if (
				event.defaultPrevented ||
				event.isComposing ||
				event.altKey ||
				event.ctrlKey ||
				event.metaKey ||
				typingIn(event.target)
			)
				return;
			const current = magicPenStore.getState().locked;
			if (event.key === "0" || (event.key === "Escape" && current !== null)) {
				event.preventDefault();
				lockMagicNote(null);
				return;
			}
			const slot = magicSlotForKey(event.key, notes.length);
			if (slot === null) return;
			event.preventDefault();
			lockMagicNote(current === slot ? null : slot);
		};
		window.addEventListener("keydown", onKeyDown);
		return () => window.removeEventListener("keydown", onKeyDown);
	}, [armed, notes.length]);

	return (
		<>
			<button
				type="button"
				aria-pressed={tool}
				aria-label={t("writing.magic.tool")}
				title={t("writing.magic.toolHint")}
				data-ui-action="writing.magic.tool"
				aria-keyshortcuts={armed ? armedKeys : undefined}
				data-pdf-keys={armed ? "" : undefined}
				onClick={() => setMagicTool(!tool)}
				className={cn(
					"relative flex h-7 items-center gap-1 rounded-md px-2 text-xs outline-none transition-colors focus-visible:ring-2 focus-visible:ring-ring/50",
					tool
						? "bg-background text-foreground"
						: "text-muted-foreground hover:text-foreground",
				)}
			>
				<WandSparkles className="size-3.5" aria-hidden />
				{locked !== null && lockedNote ? (
					<span className="font-mono text-[0.625rem] tabular-nums" aria-hidden>
						{magicSlotKey(locked)}
					</span>
				) : null}
			</button>
			{lockedNote ? (
				<span
					role="status"
					className="flex h-6 min-w-0 items-center gap-0.5 rounded-full bg-accent pr-0.5 pl-2 text-accent-foreground text-xs"
				>
					<span className="max-w-[9rem] truncate">
						{t("writing.magic.locked", { name: lockedNote.label })}
					</span>
					<button
						type="button"
						aria-label={t("writing.magic.unlock")}
						title={t("writing.magic.unlock")}
						data-ui-action="writing.magic.unlock"
						onClick={() => lockMagicNote(null)}
						className="flex size-5 items-center justify-center rounded-full outline-none hover:bg-background/60 focus-visible:ring-2 focus-visible:ring-ring/50"
					>
						<X className="size-3" aria-hidden />
					</button>
				</span>
			) : null}
		</>
	);
}
