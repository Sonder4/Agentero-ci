import type { EditorState } from "@codemirror/state";
import type { SlateEditor } from "platejs";
import {
	hasSelectedBlocks,
	serializeSelectedBlocksAsMarkdown,
} from "@/lib/markdown/block-selection";
import { serializeSelectionAsMarkdown } from "@/lib/markdown/selection-markdown";

/** Read the live selection, or the live document when the caret is collapsed. */
export function markdownQuoteText(
	editor: SlateEditor,
	source: EditorState | null,
	serialize: () => string,
): string {
	if (source) {
		const { from, to } = source.selection.main;
		const selected = source.sliceDoc(from, to);
		return selected.trim() ? selected : source.doc.toString();
	}
	const selected = hasSelectedBlocks(editor)
		? serializeSelectedBlocksAsMarkdown(editor)
		: serializeSelectionAsMarkdown(editor);
	return selected.trim() ? selected : serialize();
}
