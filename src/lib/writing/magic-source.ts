/**
 * The magic pen on LaTeX source: a small wand by a selection in a writing
 * project's source pane opens the same wheel as the PDF, with the file and
 * lines of the selection. The palette command does the same for the active
 * editor. After Papilot's magic pen (MIT, Copyright 2026 Cui Chen).
 */

import { type EditorState, StateField } from "@codemirror/state";
import { type EditorView, showTooltip, type Tooltip } from "@codemirror/view";
import i18n from "@/i18n";
import type { SelectionInput } from "@/lib/agent/selection-store";
import { getActiveTexEditor } from "@/lib/tex/editor-navigation";
import { openMagicWheel } from "@/lib/writing/magic-pen";

/** The selection in ${path} as Agent context, or null when empty. */
export function sourceSelection(
	state: EditorState,
	path: string,
): SelectionInput | null {
	const { from, to } = state.selection.main;
	const text = state.sliceDoc(from, to);
	if (!text.trim()) return null;
	return {
		text,
		sourcePath: path,
		origin: "markdown",
		surface: "text",
		lineFrom: state.doc.lineAt(from).number,
		// A selection ending at a line start does not take that line.
		lineTo: state.doc.lineAt(Math.max(from, to - 1)).number,
	};
}

/** Open the wheel for the selection in ${view}, at ${point} or its end. */
export function openMagicWheelForSource(
	view: EditorView,
	path: string,
	point?: { x: number; y: number },
): boolean {
	const selection = sourceSelection(view.state, path);
	if (!selection) return false;
	const end = view.coordsAtPos(view.state.selection.main.head);
	const box = view.dom.getBoundingClientRect();
	openMagicWheel({
		x: point?.x ?? end?.right ?? box.left + box.width / 2,
		y: point?.y ?? end?.bottom ?? box.top + box.height / 2,
		target: { quote: selection.text, selection: Promise.resolve(selection) },
	});
	return true;
}

/** The palette command: the active writing source editor's selection. */
export function openMagicWheelForActiveSource(): boolean {
	const editor = getActiveTexEditor();
	if (editor?.owner !== "writing") return false;
	return openMagicWheelForSource(editor.view, editor.path);
}

const SVG = "http://www.w3.org/2000/svg";
const WAND = [
	"m21.64 3.64-1.28-1.28a1.21 1.21 0 0 0-1.72 0L2.36 18.64a1.21 1.21 0 0 0 0 1.72l1.28 1.28a1.2 1.2 0 0 0 1.72 0L21.64 5.36a1.2 1.2 0 0 0 0-1.72",
	"m14 7 3 3",
	"M5 6v4",
	"M19 14v4",
	"M10 2v2",
	"M7 8H3",
	"M21 16h-4",
	"M11 3H9",
];

function wandIcon(): SVGSVGElement {
	const svg = document.createElementNS(SVG, "svg");
	for (const [name, value] of Object.entries({
		viewBox: "0 0 24 24",
		width: "14",
		height: "14",
		fill: "none",
		stroke: "currentColor",
		"stroke-width": "2",
		"stroke-linecap": "round",
		"stroke-linejoin": "round",
		"aria-hidden": "true",
	}))
		svg.setAttribute(name, value);
	for (const d of WAND) {
		const path = document.createElementNS(SVG, "path");
		path.setAttribute("d", d);
		svg.append(path);
	}
	return svg;
}

/**
 * The wand by a non-empty selection, in editors where ${getPath} gives a
 * writing project's .tex path.
 */
export function magicSourceButton(getPath: () => string | null) {
	const tooltip = (state: EditorState): Tooltip | null => {
		const { main } = state.selection;
		if (main.empty || !getPath()) return null;
		return {
			pos: main.head,
			above: main.head < main.anchor,
			strictSide: false,
			arrow: false,
			create: (view) => {
				const button = document.createElement("button");
				const label = i18n.t("sidebar:writing.magic.open");
				button.type = "button";
				button.dataset.uiAction = "source.selection.magic";
				button.setAttribute("aria-label", label);
				button.title = label;
				button.className =
					"flex size-6 items-center justify-center rounded text-muted-foreground outline-none hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50";
				button.append(wandIcon());
				// Keep the editor's focus and selection.
				button.addEventListener("mousedown", (event) => event.preventDefault());
				button.addEventListener("click", () => {
					const path = getPath();
					if (!path) return;
					const box = button.getBoundingClientRect();
					openMagicWheelForSource(view, path, {
						x: box.left + box.width / 2,
						y: box.top + box.height / 2,
					});
				});
				return { dom: button };
			},
		};
	};
	return StateField.define<Tooltip | null>({
		create: tooltip,
		update: (value, transaction) =>
			transaction.docChanged || transaction.selection
				? tooltip(transaction.state)
				: value,
		provide: (field) =>
			showTooltip.compute([field], (state) => state.field(field)),
	});
}
