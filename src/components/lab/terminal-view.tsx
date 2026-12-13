/**
 * Workspace terminal tab: xterm.js in the webview, a real PTY in the Host.
 *
 * One tab owns one shell. Closing the tab kills it; switching to another tab
 * keeps it alive because Dockview keeps the panel shell mounted. Output is
 * pulled one chunk at a time and xterm's write callback gates the next read, so
 * a flooding command cannot outrun the renderer.
 *
 * `machine` (from the Research Lab machine registry) opens an interactive SSH
 * shell on that server instead of the local login shell.
 */

import { FitAddon } from "@xterm/addon-fit";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { WebglAddon } from "@xterm/addon-webgl";
import { Terminal } from "@xterm/xterm";
import { useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import { errorText } from "@/lib/core/error";
import { notifyError } from "@/lib/core/notify";
import { openExternalUrl } from "@/lib/core/open-external";
import {
	decodeTerminalData,
	killTerminal,
	readTerminal,
	resizeTerminal,
	spawnTerminal,
	writeTerminal,
} from "@/lib/terminal/ipc";
import {
	terminalFontFamily,
	terminalTheme,
	watchTerminalTheme,
} from "@/lib/terminal/theme";

import "@xterm/xterm/css/xterm.css";

const SCROLLBACK_LINES = 5_000;
const TERMINAL_FONT_SIZE = 12;
const FIT_DEBOUNCE_MS = 70;
/** Keys that should flush batching immediately instead of waiting 4 ms. */
const COMMAND_END_KEYS = ["\r", "\n", "\x03", "\x04", "\x1b"];
/** A disposed xterm can drop the write callback; never wedge the pump on it. */
const WRITE_CALLBACK_TIMEOUT_MS = 1_000;

function isMacPlatform(): boolean {
	return /Mac|iPhone|iPad|iPod/.test(navigator.platform);
}

async function copyText(text: string): Promise<void> {
	try {
		await navigator.clipboard.writeText(text);
	} catch {
		// WKWebView can reject the async clipboard without a user gesture.
		const area = document.createElement("textarea");
		area.value = text;
		area.setAttribute("readonly", "");
		area.style.position = "fixed";
		area.style.opacity = "0";
		document.body.appendChild(area);
		area.select();
		try {
			document.execCommand("copy");
		} finally {
			area.remove();
		}
	}
}

function loadGpuRenderer(term: Terminal): void {
	try {
		const webgl = new WebglAddon();
		webgl.onContextLoss(() => {
			webgl.dispose();
		});
		term.loadAddon(webgl);
	} catch {
		// WebGL2 is unavailable (or the context was lost); the DOM renderer is
		// the fallback and stays perfectly usable.
	}
}

export type TerminalViewProps = {
	/** Machine id from the Research Lab registry; `/`-free virtual path segment. */
	machine: string | null;
	/** Local working directory; ignored for SSH sessions. */
	cwd: string | null;
	/** Dockview keeps inactive panels mounted; only fit/focus when visible. */
	active: boolean;
};

export function TerminalView({ machine, cwd, active }: TerminalViewProps) {
	const { t } = useTranslation("app");
	const hostRef = useRef<HTMLDivElement>(null);
	const termRef = useRef<Terminal | null>(null);
	const fitRef = useRef<FitAddon | null>(null);
	const activeRef = useRef(active);
	activeRef.current = active;

	useEffect(() => {
		const host = hostRef.current;
		if (!host) return;
		let disposed = false;
		let sessionId: string | null = null;
		let exited = false;
		let fitting = 0;
		let settleWrite: (() => void) | null = null;

		const term = new Terminal({
			cursorBlink: true,
			fontFamily: terminalFontFamily(),
			fontSize: TERMINAL_FONT_SIZE,
			lineHeight: 1.2,
			macOptionIsMeta: isMacPlatform(),
			rightClickSelectsWord: true,
			scrollback: SCROLLBACK_LINES,
			theme: terminalTheme(),
			allowProposedApi: true,
		});
		const fit = new FitAddon();
		term.loadAddon(fit);
		term.loadAddon(
			new WebLinksAddon((_event, uri) => void openExternalUrl(uri)),
		);
		term.open(host);
		loadGpuRenderer(term);
		termRef.current = term;
		fitRef.current = fit;

		const surface = t("terminal.surface", { defaultValue: "终端" });
		host.setAttribute("aria-label", surface);
		host.dataset.uiAction = "lab.terminal.surface";
		term.textarea?.setAttribute("data-ui-action", "lab.terminal.input");
		term.textarea?.setAttribute("aria-label", surface);

		const applySize = () => {
			if (disposed) return;
			try {
				fit.fit();
			} catch {
				// The panel may be zero-sized while a tab group is collapsed.
				return;
			}
			const id = sessionId;
			if (!id || exited) return;
			void resizeTerminal(id, term.cols, term.rows).catch(() => undefined);
		};

		const scheduleFit = () => {
			if (fitting) window.clearTimeout(fitting);
			fitting = window.setTimeout(applySize, FIT_DEBOUNCE_MS);
		};

		const observer = new ResizeObserver(scheduleFit);
		observer.observe(host);

		// xterm's write callback resolves the pump; a disposed terminal must not
		// wedge the loop, so the timeout releases it as well.
		const writeChunk = (data: Uint8Array) =>
			new Promise<void>((resolve) => {
				const timer = window.setTimeout(() => {
					settleWrite = null;
					resolve();
				}, WRITE_CALLBACK_TIMEOUT_MS);
				settleWrite = () => {
					window.clearTimeout(timer);
					settleWrite = null;
					resolve();
				};
				term.write(data, () => settleWrite?.());
			});

		const pump = async (id: string) => {
			while (!disposed) {
				let chunk: Awaited<ReturnType<typeof readTerminal>>;
				try {
					chunk = await readTerminal(id);
				} catch (error) {
					if (!disposed) {
						notifyError(
							errorText(error) ||
								t("terminal.readFailed", { defaultValue: "终端读取失败" }),
						);
					}
					return;
				}
				if (disposed) return;
				if (chunk.data) await writeChunk(decodeTerminalData(chunk.data));
				if (chunk.exited) {
					exited = true;
					term.write(
						`\r\n\x1b[2m[${t("terminal.sessionEnded", { defaultValue: "会话结束" })}${
							chunk.exitCode === null ? "" : ` (${chunk.exitCode})`
						}]\x1b[0m\r\n`,
					);
					return;
				}
			}
		};

		const start = async () => {
			applySize();
			try {
				const spawned = await spawnTerminal({
					cols: term.cols,
					rows: term.rows,
					cwd: cwd ?? undefined,
					machine: machine ?? undefined,
				});
				if (disposed) {
					void killTerminal(spawned.id).catch(() => undefined);
					return;
				}
				sessionId = spawned.id;
				applySize();
				await pump(spawned.id);
			} catch (error) {
				if (disposed) return;
				term.write(
					`\x1b[31m${errorText(error) || t("terminal.spawnFailed", { defaultValue: "无法打开终端" })}\x1b[0m\r\n`,
				);
			}
		};

		const dataSub = term.onData((data) => {
			const id = sessionId;
			if (!id || exited) return;
			void writeTerminal(id, data).catch(() => undefined);
		});

		term.attachCustomKeyEventHandler((event) => {
			if (event.type !== "keydown") return true;
			const mod = isMacPlatform() ? event.metaKey : event.ctrlKey;
			if (!mod) return true;
			if (event.key === "c" && term.hasSelection()) {
				void copyText(term.getSelection());
				term.clearSelection();
				return false;
			}
			if (event.key === "v") {
				void navigator.clipboard
					?.readText()
					.then((text) => {
						const id = sessionId;
						if (id && !exited) return writeTerminal(id, text);
					})
					.catch(() => undefined);
				return false;
			}
			if (event.key === "k") {
				term.clear();
				return false;
			}
			if (COMMAND_END_KEYS.includes(event.key)) return true;
			return true;
		});

		void start();
		term.focus();

		return () => {
			disposed = true;
			settleWrite?.();
			dataSub.dispose();
			observer.disconnect();
			if (fitting) window.clearTimeout(fitting);
			const id = sessionId;
			if (id && !exited) void killTerminal(id).catch(() => undefined);
			term.dispose();
			termRef.current = null;
			fitRef.current = null;
		};
	}, [machine, cwd, t]);

	// Re-theme without restarting the shell, and refit/focus when shown again.
	useEffect(() => {
		const term = termRef.current;
		if (!term) return;
		const stop = watchTerminalTheme(() => {
			term.options.theme = terminalTheme();
			term.options.fontFamily = terminalFontFamily();
		});
		return stop;
	}, []);

	useEffect(() => {
		if (!active) return;
		const term = termRef.current;
		const fit = fitRef.current;
		if (!term || !fit) return;
		try {
			fit.fit();
		} catch {
			// Zero-sized panel.
		}
		term.focus();
	}, [active]);

	return (
		<div className="flex h-full min-h-0 w-full flex-col overflow-hidden bg-card">
			<div ref={hostRef} className="h-full min-h-0 w-full p-2" />
		</div>
	);
}
