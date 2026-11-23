import type { ChatGptSelectionSource } from "@/lib/chatgpt/window";
import type { DocTab } from "@/lib/workspace/tabs/types";
import { markdownEditorFor } from "@/lib/workspace/viewer/markdown-editor-registry";

/** Resolve by view id: a sibling pane or an old pinned quote is not the target. */
export function markdownDocumentQuote(
	tab: Pick<DocTab, "id" | "title"> | null,
): ({ text: string } & ChatGptSelectionSource) | null {
	if (!tab) return null;
	const quote = markdownEditorFor(tab.id)?.getQuote?.();
	return quote?.text.trim() ? { ...quote, sourceTitle: tab.title } : null;
}
