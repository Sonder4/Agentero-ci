import { EditorState } from "@codemirror/state";
import { MarkdownPlugin } from "@platejs/markdown";
import { BlockSelectionPlugin } from "@platejs/selection/react";
import { createSlateEditor, createSlatePlugin } from "platejs";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// Keep the quote pipeline and stores real; replace only native/presentation IO.
vi.mock("@tauri-apps/api/window", () => ({
	getCurrentWindow: () => ({ label: "main" }),
}));
vi.mock("@/i18n", () => ({ default: { t: (key: string) => key } }));
vi.mock("@/lib/core/tauri", async (importOriginal) => ({
	...(await importOriginal<typeof import("@/lib/core/tauri")>()),
	isTauri: () => true,
}));
vi.mock("@/lib/core/clipboard", () => ({ copyTextToClipboard: vi.fn() }));
vi.mock("@/lib/core/notify", () => ({ notifyError: vi.fn() }));
vi.mock("@/lib/core/open-external", () => ({ openExternalUrl: vi.fn() }));
vi.mock("@/lib/shell/ui-store", () => ({ openRightTabInRail: vi.fn() }));

import { markdownDocumentQuote } from "@/lib/chatgpt/document-quote";
import {
	CHAT_SITES,
	chatGptSidebarStore,
	setChatSite,
} from "@/lib/chatgpt/store";
import { openChatGptQuote } from "@/lib/chatgpt/window";
import { copyTextToClipboard } from "@/lib/core/clipboard";
import { notifyError } from "@/lib/core/notify";
import { openExternalUrl } from "@/lib/core/open-external";
import { markdownQuoteText } from "@/lib/markdown/quote-text";
import { openRightTabInRail } from "@/lib/shell/ui-store";
import { registerMarkdownEditor } from "@/lib/workspace/viewer/markdown-editor-registry";

const cleanups: (() => void)[] = [];
beforeEach(() => {
	vi.clearAllMocks();
	chatGptSidebarStore.setState({
		requestId: 0,
		pendingPrompt: null,
		quotes: [],
		site: "chatgpt",
	});
});
afterEach(() => {
	for (const cleanup of cleanups.splice(0)) cleanup();
	chatGptSidebarStore.setState({
		requestId: 0,
		pendingPrompt: null,
		quotes: [],
		site: "chatgpt",
	});
});

function editor() {
	return createSlateEditor({
		plugins: [
			createSlatePlugin({ key: "p", node: { isElement: true } }),
			MarkdownPlugin,
			BlockSelectionPlugin,
		],
		value: [
			{ id: "a", type: "p", children: [{ text: "First paragraph" }] },
			{ id: "b", type: "p", children: [{ text: "Live second paragraph" }] },
		],
	});
}

function register(
	id: string,
	getQuoteText: () => string,
	sourcePath = "E:/vault/note.md",
) {
	const cleanup = registerMarkdownEditor(id, {
		toggleSource: () => {},
		hasPendingSource: () => false,
		flushSource: async () => true,
		getQuote: () => ({ text: getQuoteText(), sourcePath }),
	});
	cleanups.push(cleanup);
	return cleanup;
}

describe("quote the current Markdown document without a context menu", () => {
	it("prefers the actual rich text selection over the full document", () => {
		const ed = editor();
		ed.tf.select({
			anchor: { path: [1, 0], offset: 5 },
			focus: { path: [1, 0], offset: 11 },
		});
		const serialize = vi.fn(() => "Full unsaved document");
		expect(markdownQuoteText(ed, null, serialize).trim()).toBe("second");
		expect(serialize).not.toHaveBeenCalled();
	});
	it("quotes selected blocks rather than a stale caret selection", () => {
		const ed = editor();
		ed.tf.select({
			anchor: { path: [0, 0], offset: 0 },
			focus: { path: [0, 0], offset: 5 },
		});
		ed.setOption(BlockSelectionPlugin, "selectedIds", new Set(["b"]));
		expect(markdownQuoteText(ed, null, () => "Full document").trim()).toBe(
			"Live second paragraph",
		);
	});
	it("uses the live serializer, including unsaved changes, with no selection", () => {
		const ed = editor();
		ed.tf.select({
			anchor: { path: [0, 0], offset: 2 },
			focus: { path: [0, 0], offset: 2 },
		});
		const serialize = () => ed.getApi(MarkdownPlugin).markdown.serialize();
		ed.tf.insertText("UNSAVED");
		expect(markdownQuoteText(ed, null, serialize)).toContain("FiUNSAVEDrst");
	});
	it("reads the CodeMirror selection instead of the hidden rich text surface", () => {
		const source = EditorState.create({
			doc: "Live source draft",
			selection: { anchor: 5, head: 11 },
		});
		const serialize = vi.fn(() => "Stale rich text");
		expect(markdownQuoteText(editor(), source, serialize)).toBe("source");
		expect(serialize).not.toHaveBeenCalled();
	});
	it("uses the whole live source document when CodeMirror has only a caret", () => {
		const source = EditorState.create({
			doc: "---\ntitle: Draft\n---\nUnsaved 中文",
			selection: { anchor: 2 },
		});
		expect(markdownQuoteText(editor(), source, () => "Stale")).toBe(
			source.doc.toString(),
		);
	});
	it("resolves the active view id and preserves its source attribution", () => {
		register("view-a", () => "Canonical draft");
		register("view-b", () => "Split unsaved draft");
		const tab = { id: "view-b", path: "E:/vault/note.md", title: "Note" };
		expect(markdownDocumentQuote(tab)).toEqual({
			text: "Split unsaved draft",
			sourcePath: tab.path,
			sourceTitle: "Note",
		});
		expect(markdownDocumentQuote({ ...tab, id: "view-a" })?.text).toBe(
			"Canonical draft",
		);
	});
	it("rejects missing, unmounted and empty documents instead of borrowing another pane", () => {
		register("view-other", () => "Other pane");
		const tab = { id: "view-empty", path: "E:/vault/empty.md", title: "Empty" };
		expect(markdownDocumentQuote(null)).toBeNull();
		expect(markdownDocumentQuote(tab)).toBeNull();
		const unregister = register(tab.id, () => " \n ");
		expect(markdownDocumentQuote(tab)).toBeNull();
		unregister();
		expect(markdownDocumentQuote(tab)).toBeNull();
	});
	it("attributes a paper note to its actual NOTES.md rather than the tab's paper directory", () => {
		register(
			"view-notes",
			() => "Note draft",
			"E:/vault/papers/paper/NOTES.md",
		);
		expect(
			markdownDocumentQuote({ id: "view-notes", title: "Paper title" })
				?.sourcePath,
		).toBe("E:/vault/papers/paper/NOTES.md");
	});
	it.each(
		CHAT_SITES,
	)("keeps the current %s site when quoting a live document", async (site) => {
		const ed = editor();
		ed.tf.select({
			anchor: { path: [0, 0], offset: 2 },
			focus: { path: [0, 0], offset: 2 },
		});
		ed.tf.insertText("UNSAVED");
		register("view-live", () =>
			markdownQuoteText(ed, null, () =>
				ed.getApi(MarkdownPlugin).markdown.serialize(),
			),
		);
		setChatSite(site);
		const quote = markdownDocumentQuote({ id: "view-live", title: "Note" });
		expect(quote).not.toBeNull();
		if (!quote)
			throw new Error("Expected a quote from the registered document");

		await openChatGptQuote(quote.text, quote);

		const state = chatGptSidebarStore.getState();
		expect(state.site).toBe(site);
		expect(state.quotes).toHaveLength(1);
		expect(state.quotes[0]).toMatchObject({
			text: quote.text.trim(),
			source: "Note — note.md",
		});
		expect(state.quotes[0].text).toContain("FiUNSAVEDrst");
		expect(state.pendingPrompt).toBeNull();
		expect(state.requestId).toBe(1);
		expect(openRightTabInRail).toHaveBeenCalledWith("chatgpt");
		expect(copyTextToClipboard).not.toHaveBeenCalled();
		expect(openExternalUrl).not.toHaveBeenCalled();
		expect(notifyError).not.toHaveBeenCalled();
	});
});
