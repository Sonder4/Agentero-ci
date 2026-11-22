/**
 * Magic pen: quick notes picked on a wheel over a selection in a writing
 * project's PDF or its LaTeX source. The design, presets and wording follow
 * Papilot's magic pen (github.com/PapilotAI/papilot, MIT, Copyright 2026 Cui
 * Chen).
 *
 * Five presets read in the interface language. Settings may rename, rewrite,
 * add or remove notes, up to eight: a direction still picks that many
 * reliably, and number keys 1–8 reach them clockwise from the top. Only the
 * differences from the presets are saved, so an untouched preset keeps
 * following the language.
 */

import { createStore } from "zustand/vanilla";
import type { SelectionInput } from "@/lib/agent/selection-store";
import {
	readJsonStorage,
	removeStorageKey,
	writeJsonStorage,
} from "@/lib/core/storage";

export const MAGIC_NOTE_LIMIT = 8;

/** Icons a note can take; the wheel maps each to a lucide icon. */
export const MAGIC_NOTE_ICONS = [
	"sparkles",
	"shorten",
	"runt",
	"link",
	"verify",
	"pen",
	"spellcheck",
	"paragraph",
	"expand",
	"sigma",
	"book",
	"lightbulb",
	"comments",
	"question",
	"flag",
	"chart",
	"globe",
	"code",
	"checklist",
	"tool",
] as const;

export type MagicNoteIcon = (typeof MAGIC_NOTE_ICONS)[number];

export type MagicNote = {
	id: string;
	/** Short name for the wheel. */
	label: string;
	/** What the Agent is asked to do with the selection. */
	instruction: string;
	icon: MagicNoteIcon;
};

/** A saved note: only the fields that differ from the preset with its id. */
export type SavedMagicNote = {
	id: string;
	label?: string;
	instruction?: string;
	icon?: MagicNoteIcon;
};

type Translate = (key: string) => string;

const PRESETS: ReadonlyArray<{ id: string; icon: MagicNoteIcon }> = [
	{ id: "polish", icon: "sparkles" },
	{ id: "shorten", icon: "shorten" },
	{ id: "runt", icon: "runt" },
	{ id: "connect", icon: "link" },
	{ id: "verify", icon: "verify" },
];

export function presetMagicNotes(t: Translate): MagicNote[] {
	return PRESETS.map(({ id, icon }) => ({
		id,
		icon,
		label: t(`sidebar:writing.magic.preset.${id}.label`),
		instruction: t(`sidebar:writing.magic.preset.${id}.instruction`),
	}));
}

function isMagicNoteIcon(value: unknown): value is MagicNoteIcon {
	return MAGIC_NOTE_ICONS.includes(value as MagicNoteIcon);
}

/** The saved list in full. A note without a name or instruction is dropped. */
export function resolveMagicNotes(
	saved: SavedMagicNote[] | null,
	presets: MagicNote[],
): MagicNote[] {
	if (!saved) return presets;
	return saved
		.map((note) => {
			const preset = presets.find((item) => item.id === note.id);
			return {
				id: note.id,
				label: note.label ?? preset?.label ?? "",
				instruction: note.instruction ?? preset?.instruction ?? "",
				icon: isMagicNoteIcon(note.icon)
					? note.icon
					: (preset?.icon ?? "comments"),
			};
		})
		.filter((note) => note.label.trim() && note.instruction.trim())
		.slice(0, MAGIC_NOTE_LIMIT);
}

/** What to save for `notes`: null while they equal the presets. */
export function storedMagicNotes(
	notes: MagicNote[],
	presets: MagicNote[],
): SavedMagicNote[] | null {
	if (JSON.stringify(notes) === JSON.stringify(presets)) return null;
	return notes.map((note) => {
		const preset = presets.find((item) => item.id === note.id);
		return {
			id: note.id,
			...(note.label !== preset?.label ? { label: note.label } : {}),
			...(note.instruction !== preset?.instruction
				? { instruction: note.instruction }
				: {}),
			...(note.icon !== preset?.icon ? { icon: note.icon } : {}),
		};
	});
}

/** The number key shown for a slot. */
export const magicSlotKey = (index: number) => String((index + 1) % 10);

/** The slot a number key picks, or null when it picks none. */
export function magicSlotForKey(key: string, count: number): number | null {
	if (!/^[1-9]$/.test(key)) return null;
	const slot = Number(key) - 1;
	return slot < count ? slot : null;
}

const STORAGE_KEY = "agentero.magicPen.v1";

function readSaved(): SavedMagicNote[] | null {
	const value = readJsonStorage<unknown>(STORAGE_KEY, null);
	if (!Array.isArray(value)) return null;
	return value.filter(
		(note): note is SavedMagicNote =>
			typeof note === "object" &&
			note !== null &&
			typeof (note as SavedMagicNote).id === "string",
	);
}

/** What a pick sends: the quote, and its source once SyncTeX has answered. */
export type MagicTarget = {
	quote: string;
	selection: Promise<SelectionInput>;
};

export type MagicWheel = {
	/** Viewport point the wheel centers on. */
	x: number;
	y: number;
	target: MagicTarget;
};

type MagicPenState = {
	saved: SavedMagicNote[] | null;
	/** The magic pen tool is on in the writing project panel. */
	tool: boolean;
	/** Slot kept on the pen: each selection sends it without the wheel. */
	locked: number | null;
	wheel: MagicWheel | null;
};

export const magicPenStore = createStore<MagicPenState>(() => ({
	saved: readSaved(),
	tool: false,
	locked: null,
	wheel: null,
}));

// Settings edits the list in its own window; both share local storage.
if (typeof window !== "undefined") {
	window.addEventListener("storage", (event) => {
		if (event.key === STORAGE_KEY)
			magicPenStore.setState({ saved: readSaved() });
	});
}

export function saveMagicNotes(notes: MagicNote[], presets: MagicNote[]): void {
	const saved = storedMagicNotes(notes.slice(0, MAGIC_NOTE_LIMIT), presets);
	if (saved) writeJsonStorage(STORAGE_KEY, saved);
	else removeStorageKey(STORAGE_KEY);
	magicPenStore.setState({ saved });
}

export function setMagicTool(on: boolean): void {
	magicPenStore.setState(on ? { tool: true } : { tool: false, locked: null });
}

/** Keep a slot on the pen (which turns the tool on), or release it. */
export function lockMagicNote(slot: number | null): void {
	magicPenStore.setState(
		slot === null ? { locked: null } : { tool: true, locked: slot },
	);
}

export function openMagicWheel(wheel: MagicWheel): void {
	magicPenStore.setState({ wheel });
}

export function closeMagicWheel(): void {
	magicPenStore.setState({ wheel: null });
}
