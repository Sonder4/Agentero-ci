import { BaseIndentPlugin } from "@platejs/indent";
import { BaseListPlugin } from "@platejs/list";
import { MarkdownPlugin } from "@platejs/markdown";
import { createSlateEditor, createSlatePlugin, KEYS } from "platejs";
import { describe, expect, it } from "vitest";

import { MarkdownKit } from "@/components/editor/plugins/markdown-kit";
import { deserializeMarkdownBody } from "@/lib/markdown/deserialize-md";

// Permanent regression for F5 (#33): opening an Obsidian note in the WYSIWYG
// editor and saving it must keep every task's checked state. The list marker
// may be normalized to `*` (known, accepted behavior); the state may not move.

const TestParagraphPlugin = createSlatePlugin({
	key: KEYS.p,
	node: { isElement: true },
});

function createEditor() {
	return createSlateEditor({
		plugins: [
			TestParagraphPlugin,
			BaseIndentPlugin.configure({
				inject: { targetPlugins: [KEYS.p] },
			}),
			BaseListPlugin.configure({
				inject: { targetPlugins: [KEYS.p] },
			}),
			...MarkdownKit,
		],
	});
}

function load(markdown: string) {
	const editor = createEditor();
	editor.children = deserializeMarkdownBody(editor, markdown);
	return editor;
}

function save(editor: ReturnType<typeof createEditor>) {
	return editor.getApi(MarkdownPlugin).markdown.serialize();
}

/** Task text → checked flag, read from saved Markdown (marker-agnostic). */
function taskStates(markdown: string): Record<string, boolean> {
	const out: Record<string, boolean> = {};
	for (const line of markdown.split("\n")) {
		const m = /^\s*[-*+] \[([ xX])\] (.+)$/.exec(line);
		if (m) out[m[2].trim()] = m[1] !== " ";
	}
	return out;
}

describe("task list round trip (F5)", () => {
	it("keeps unchecked tasks unchecked and checked tasks checked", () => {
		const saved = save(load("- [ ] open\n- [x] done\n- [X] upper\n"));
		expect(taskStates(saved)).toEqual({
			open: false,
			done: true,
			upper: true,
		});
	});

	it("stores the checked flag on the node, not only in the text", () => {
		const nodes = load("- [ ] open\n- [x] done\n").children as Array<
			Record<string, unknown>
		>;
		expect(nodes.map((n) => [n.listStyleType, n.checked])).toEqual([
			["todo", false],
			["todo", true],
		]);
	});

	it("keeps nested and mixed-list task states", () => {
		const source = [
			"- [ ] parent open",
			"  - [x] child done",
			"  - [ ] child open",
			"- plain bullet",
			"- [x] parent done",
			"",
		].join("\n");
		const saved = save(load(source));
		expect(taskStates(saved)).toEqual({
			"parent open": false,
			"child done": true,
			"child open": false,
			"parent done": true,
		});
		expect(saved).toMatch(/^[-*] plain bullet$/m);
	});

	it("does not flip task state when other text in the note is edited", () => {
		const editor = load("Intro\n\n- [ ] open\n- [x] done\n");
		editor.tf.insertText(" edited", { at: { path: [0, 0], offset: 5 } });
		const saved = save(editor);
		expect(saved).toMatch(/^Intro edited$/m);
		expect(taskStates(saved)).toEqual({ open: false, done: true });
	});

	it("is stable across repeated open/save cycles", () => {
		const once = save(load("- [ ] open\n- [x] done\n"));
		const twice = save(load(once));
		expect(twice).toBe(once);
		expect(taskStates(twice)).toEqual({ open: false, done: true });
	});
});
