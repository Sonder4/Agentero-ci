import { exists, lstat, mkdir } from "@tauri-apps/plugin-fs";
import i18n from "@/i18n";
import { commands } from "@/lib/core/bindings";
import { normalizeLocalPath } from "@/lib/core/path";
import { readVaultBytes, writeVaultBytes } from "@/lib/vault/fs";
import { joinVaultPath } from "@/lib/vault/path";
import { scheduleTreeRefresh } from "@/lib/vault/store";

const CHAT_PATH = /^\/(?:g\/g-[a-z\d-]+\/)?c\/([a-z\d-]{1,128})\/?$/i;
const encoder = new TextEncoder();

export async function readChatGptMarkdown() {
	const result = await commands.chatgptSidebarSnapshot();
	if (result.status === "error") throw new Error(result.error);
	const snapshot = result.data;
	if (!snapshot) return null;
	const path = snapshot.path.match(CHAT_PATH);
	if (!path || !snapshot.messages.length) return null;
	const escapeMarkdown = (text: string) =>
		text
			.replace(
				/[&<>]/g,
				(char) =>
					({
						"&": "&amp;",
						"<": "&lt;",
						">": "&gt;",
					})[char] ?? char,
			)
			.replace(/[\\\x60*_{}[\]()#+\-.!|~]/g, "\\$&");
	const title = snapshot.title.replace(/\s+/g, " ").trim() || "ChatGPT";
	const sections = snapshot.messages.map(({ role, text, images }) =>
		[
			role === "user" ? "## User" : "## ChatGPT",
			escapeMarkdown(text.replace(/\r\n?/g, "\n")).split("\n").join("  \n"),
			...images
				.filter(({ alt }) => alt)
				.map(({ alt }) => escapeMarkdown(alt.replace(/\s+/g, " "))),
		]
			.filter(Boolean)
			.join("\n\n"),
	);
	const bytes = encoder.encode(
		[
			`# ${escapeMarkdown(title)}`,
			`[ChatGPT](https://chatgpt.com${path[0]})`,
			...sections,
			"",
		].join("\n\n"),
	);
	const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
	const hash = Array.from(digest, (byte) =>
		byte.toString(16).padStart(2, "0"),
	).join("");
	return {
		filename: `chat-${path[1]}-${hash.slice(0, 16)}.md`,
		bytes,
		complete: snapshot.messages.at(-1)?.role === "assistant",
	};
}

export async function saveChatGptMarkdown(
	vault: string,
	snapshot: NonNullable<Awaited<ReturnType<typeof readChatGptMarkdown>>>,
	stillCurrent: () => boolean,
): Promise<string | null> {
	const folder = normalizeLocalPath(joinVaultPath(vault, "ChatGPT"));
	if (!stillCurrent()) return null;
	if (!(await exists(folder))) await mkdir(folder, { recursive: true });
	const directory = await lstat(folder);
	if (!directory.isDirectory || directory.isSymlink) {
		throw new Error(i18n.t("app:chatgptExport.invalidFolder"));
	}
	const path = joinVaultPath(folder, snapshot.filename);
	const previous = await lstat(path).catch(() => null);
	if (previous && (!previous.isFile || previous.isSymlink)) {
		throw new Error(i18n.t("app:chatgptExport.invalidFolder"));
	}
	if (!stillCurrent()) return null;
	if (!previous) {
		try {
			await writeVaultBytes(path, snapshot.bytes, { createNew: true });
		} catch (error) {
			const file = await lstat(path).catch(() => null);
			if (!file?.isFile || file.isSymlink) throw error;
			const existing = await readVaultBytes(path);
			if (
				existing.length !== snapshot.bytes.length ||
				!existing.every((byte, index) => byte === snapshot.bytes[index])
			) {
				throw error;
			}
		}
	}
	if (!stillCurrent()) return null;
	scheduleTreeRefresh([path]);
	return path;
}
