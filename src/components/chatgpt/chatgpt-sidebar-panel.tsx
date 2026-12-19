import { ClipboardCopy, Download, FileClock, Paperclip, X } from "lucide-react";
import {
	type ComponentProps,
	type ComponentType,
	useCallback,
	useEffect,
	useLayoutEffect,
	useRef,
	useState,
} from "react";
import { useTranslation } from "react-i18next";
import {
	ChatGPTIcon,
	ClaudeIcon,
	GeminiIcon,
} from "@/components/agent/open-in-chat";
import { Button } from "@/components/ui/button";
import { useChatGptSidebarStore, useVaultStore } from "@/hooks/use-app-stores";
import { useModalSurfaceOpen } from "@/hooks/use-modal-surface-open";
import { isBridgeVaultPath } from "@/lib/bridge/vault-scope";
import { readChatGptMarkdown, saveChatGptMarkdown } from "@/lib/chatgpt/export";
import {
	CHAT_SITES,
	type ChatGptQuote,
	type ChatSite,
	chatGptSidebarStore,
	consumeChatGptSidebarRequest,
	removeChatGptQuote,
	setChatSite,
} from "@/lib/chatgpt/store";
import { chatGptQuoteMarkdown } from "@/lib/chatgpt/window";
import { commands } from "@/lib/core/bindings";
import { copyTextToClipboard } from "@/lib/core/clipboard";
import { errorText } from "@/lib/core/error";
import { notifyError, notifySuccess } from "@/lib/core/notify";
import { getPlatformOS } from "@/lib/core/tauri";
import { cn } from "@/lib/core/utils";
import { isRemoteVaultHandle } from "@/lib/vault/remote/remote-vault";
import { getVaultPath, vaultLoadGeneration } from "@/lib/vault/store";
import { openTab } from "@/lib/workspace/navigation";

type NativeBounds = {
	x: number;
	y: number;
	width: number;
	height: number;
};

/** Brand names stay untranslated; icons carry the switcher. */
const SITE_META: Record<
	ChatSite,
	{ name: string; Icon: ComponentType<ComponentProps<"svg">> }
> = {
	chatgpt: { name: "ChatGPT", Icon: ChatGPTIcon },
	claude: { name: "Claude", Icon: ClaudeIcon },
	gemini: { name: "Gemini", Icon: GeminiIcon },
};

function boundsFor(element: HTMLElement): NativeBounds | null {
	const rect = element.getBoundingClientRect();
	if (rect.width < 1 || rect.height < 1) return null;
	return {
		x: Math.max(0, Math.round(rect.left)),
		y: Math.max(0, Math.round(rect.top)),
		width: Math.max(1, Math.round(rect.width)),
		height: Math.max(1, Math.round(rect.height)),
	};
}

function sameBounds(left: NativeBounds | null, right: NativeBounds | null) {
	return (
		left === right ||
		(left != null &&
			right != null &&
			left.x === right.x &&
			left.y === right.y &&
			left.width === right.width &&
			left.height === right.height)
	);
}

export function ChatGptSidebarPanel({ active }: { active: boolean }) {
	const { t } = useTranslation("app");
	const requestId = useChatGptSidebarStore((state) => state.requestId);
	const quotes = useChatGptSidebarStore((state) => state.quotes);
	const site = useChatGptSidebarStore((state) => state.site);
	const slotRef = useRef<HTMLDivElement>(null);
	const frameRef = useRef<number | null>(null);
	const [bounds, setBounds] = useState<NativeBounds | null>(null);
	const pendingUpdate = useRef(Promise.resolve());
	const handledRequestRef = useRef(0);
	const [attaching, setAttaching] = useState<number | null>(null);
	const vault = useVaultStore((state) => state.vaultPath);
	const generation = vaultLoadGeneration();
	const [autoGeneration, setAutoGeneration] = useState<number | null>(null);
	const [exporting, setExporting] = useState(false);
	const capture = useRef<Promise<
		Awaited<ReturnType<typeof readChatGptMarkdown>>
	> | null>(null);
	const { name: siteName, Icon: SiteIcon } = SITE_META[site];
	const localVault =
		vault && !isBridgeVaultPath(vault) && !isRemoteVaultHandle(vault)
			? vault
			: null;
	const autoExport = localVault !== null && autoGeneration === generation;
	const readExport = useCallback(async () => {
		await pendingUpdate.current;
		if (!capture.current) {
			capture.current = readChatGptMarkdown().finally(() => {
				capture.current = null;
			});
		}
		return capture.current;
	}, []);

	const attachQuote = async (quote: ChatGptQuote) => {
		setAttaching(quote.id);
		try {
			await pendingUpdate.current;
			const result = await commands.chatgptSidebarAttachQuote(
				Array.from(quote.text).slice(0, 200).join(""),
				chatGptQuoteMarkdown(quote),
			);
			if (result.status === "error") {
				notifyError(
					result.error === "attachment_unconfirmed"
						? t("chatgptQuote.attachUnconfirmed")
						: t("chatgptQuote.attachFailed"),
				);
			} else {
				removeChatGptQuote(quote.id);
			}
		} catch (error) {
			notifyError(errorText(error));
		} finally {
			setAttaching(null);
		}
	};

	const copyQuote = async (quote: ChatGptQuote) => {
		if (!(await copyTextToClipboard(chatGptQuoteMarkdown(quote)))) {
			notifyError(t("chatgptQuote.copyFailed"));
		}
	};

	const measure = useCallback(() => {
		const slot = slotRef.current;
		if (!slot) return;
		const next = boundsFor(slot);
		setBounds((current) => (sameBounds(current, next) ? current : next));
	}, []);

	const scheduleMeasure = useCallback(() => {
		if (frameRef.current != null) {
			cancelAnimationFrame(frameRef.current);
		}
		frameRef.current = requestAnimationFrame(() => {
			frameRef.current = null;
			measure();
		});
	}, [measure]);

	useLayoutEffect(() => {
		if (!active) return;
		measure();
		const slot = slotRef.current;
		if (!slot) return;
		const observer = new ResizeObserver(scheduleMeasure);
		observer.observe(slot);
		window.addEventListener("resize", scheduleMeasure);
		return () => {
			observer.disconnect();
			window.removeEventListener("resize", scheduleMeasure);
			if (frameRef.current != null) {
				cancelAnimationFrame(frameRef.current);
				frameRef.current = null;
			}
		};
	}, [active, measure, scheduleMeasure]);

	// The chat site lives in a native child webview that the OS composites
	// above the whole HTML page, so a dialog's z-index can never cover it.
	// Hide it while a modal is up; reopening the existing webview keeps its
	// page and only restores position and visibility.
	const modalOpen = useModalSurfaceOpen();
	const visible = active && !modalOpen;
	const exportReady = Boolean(
		visible && bounds && site === "chatgpt" && localVault,
	);

	const exportMarkdown = async () => {
		if (!localVault || !exportReady || exporting) return;
		const current = () =>
			getVaultPath() === localVault &&
			vaultLoadGeneration() === generation &&
			chatGptSidebarStore.getState().site === "chatgpt";
		setExporting(true);
		try {
			const snapshot = await readExport();
			if (!snapshot) {
				notifyError(t("chatgptExport.noConversation"));
				return;
			}
			const path = await saveChatGptMarkdown(localVault, snapshot, current);
			if (path) {
				openTab(path);
				notifySuccess(t("chatgptExport.saved"));
			}
		} catch (error) {
			notifyError(t("chatgptExport.failed"), { description: errorText(error) });
		} finally {
			setExporting(false);
		}
	};

	useEffect(() => {
		if (!autoExport || !exportReady || !localVault) return;
		let cancelled = false;
		let timer: ReturnType<typeof setTimeout>;
		let observed: string | undefined;
		let saved: string | undefined;
		let reported = false;
		const current = () =>
			!cancelled &&
			getVaultPath() === localVault &&
			vaultLoadGeneration() === generation &&
			chatGptSidebarStore.getState().site === "chatgpt";
		const tick = async () => {
			try {
				const snapshot = await readExport();
				if (!current()) return;
				const filename = snapshot?.complete ? snapshot.filename : undefined;
				if (
					snapshot &&
					filename &&
					observed === filename &&
					saved !== filename
				) {
					const path = await saveChatGptMarkdown(localVault, snapshot, current);
					if (path) saved = filename;
				}
				observed = filename;
				reported = false;
			} catch (error) {
				observed = undefined;
				if (current() && !reported) {
					reported = true;
					notifyError(t("chatgptExport.failed"), {
						description: errorText(error),
					});
				}
			} finally {
				if (current()) timer = setTimeout(tick, 2000);
			}
		};
		timer = setTimeout(tick, 2000);
		return () => {
			cancelled = true;
			clearTimeout(timer);
		};
	}, [autoExport, exportReady, generation, localVault, readExport, t]);

	useEffect(() => {
		let cancelled = false;
		pendingUpdate.current = pendingUpdate.current
			.then(async () => {
				if (cancelled) return;
				if (!visible) {
					await commands.chatgptSidebarHide();
					return;
				}
				if (!bounds) return;
				const hasRequest = requestId > handledRequestRef.current;
				const query = hasRequest
					? chatGptSidebarStore.getState().pendingPrompt
					: null;
				const result = await commands.chatgptSidebarOpen(query, bounds, site);
				if (result.status === "error") {
					notifyError(result.error);
					return;
				}
				if (hasRequest) {
					handledRequestRef.current = requestId;
					consumeChatGptSidebarRequest(requestId);
				}
			})
			.catch((error) => {
				notifyError(errorText(error));
			});
		return () => {
			cancelled = true;
		};
	}, [visible, bounds, requestId, site]);

	useEffect(() => {
		if (active && site === "chatgpt") return;
		let cancelled = false;
		const timer = setTimeout(
			() => {
				pendingUpdate.current = pendingUpdate.current
					.then(async () => {
						if (cancelled) return;
						const result = await commands.chatgptSidebarSuspend();
						if (result.status === "error") notifyError(result.error);
					})
					.catch((error) => {
						notifyError(errorText(error));
					});
			},
			(getPlatformOS() === "linux" ? 2 : 10) * 60 * 1000,
		);
		return () => {
			cancelled = true;
			clearTimeout(timer);
		};
	}, [active, site]);

	useEffect(() => {
		const close = () => {
			void commands.chatgptSidebarClose();
		};
		window.addEventListener("pagehide", close);
		return () => window.removeEventListener("pagehide", close);
	}, []);

	return (
		<div className="flex h-full min-h-0 flex-col bg-background">
			<div className="flex h-8 shrink-0 items-center gap-0.5 border-b px-1.5">
				{CHAT_SITES.map((item) => {
					const { name, Icon } = SITE_META[item];
					const current = item === site;
					return (
						<Button
							key={item}
							type="button"
							variant="ghost"
							size="icon-xs"
							data-ui-action={`chat.site.${item}`}
							aria-label={name}
							aria-pressed={current}
							title={name}
							className={cn(
								"text-muted-foreground",
								current && "bg-muted text-foreground",
							)}
							onClick={() => setChatSite(item)}
						>
							<Icon />
						</Button>
					);
				})}
				{site === "chatgpt" && (
					<div className="ml-auto flex items-center gap-0.5">
						<Button
							type="button"
							variant="ghost"
							size="icon-xs"
							data-ui-action="chatgpt.export.markdown"
							aria-label={t("chatgptExport.manual")}
							title={t(
								localVault
									? "chatgptExport.manual"
									: "chatgptExport.localVault",
							)}
							disabled={!exportReady || exporting}
							onClick={() => void exportMarkdown()}
						>
							<Download />
						</Button>
						<Button
							type="button"
							variant="ghost"
							size="icon-xs"
							data-ui-action="chatgpt.export.auto"
							aria-label={t("chatgptExport.auto")}
							title={t(
								localVault
									? "chatgptExport.autoHint"
									: "chatgptExport.localVault",
							)}
							aria-pressed={autoExport}
							className={cn(autoExport && "bg-muted text-foreground")}
							disabled={!exportReady}
							onClick={() => setAutoGeneration(autoExport ? null : generation)}
						>
							<FileClock />
						</Button>
					</div>
				)}
			</div>
			{quotes.length > 0 && (
				<section
					className="max-h-52 shrink-0 space-y-2 overflow-auto border-b p-3"
					aria-label={t("chatgptQuote.selection", { count: quotes.length })}
				>
					{quotes.map((quote) => (
						<div key={quote.id} className="space-y-1.5 rounded-md bg-muted p-2">
							<details className="text-xs">
								<summary
									className="cursor-pointer truncate"
									title={quote.source}
								>
									{quote.text}
								</summary>
								{quote.source && (
									<div className="mt-1 break-all text-muted-foreground">
										{quote.source}
									</div>
								)}
								<blockquote className="mt-1 wrap-anywhere whitespace-pre-wrap">
									{quote.text}
								</blockquote>
							</details>
							<div className="flex flex-wrap items-center gap-1">
								{/* Native upload is scripted for chatgpt.com only. */}
								{site === "chatgpt" ? (
									<Button
										type="button"
										variant="outline"
										size="xs"
										data-ui-action="chatgpt.quote.attach"
										title={t("chatgptQuote.attachHint")}
										disabled={!bounds || attaching !== null}
										onClick={() => void attachQuote(quote)}
									>
										<Paperclip />
										{t(
											attaching === quote.id
												? "chatgptQuote.attaching"
												: "chatgptQuote.attach",
										)}
									</Button>
								) : null}
								<Button
									type="button"
									variant="ghost"
									size="icon-xs"
									data-ui-action="chatgpt.quote.copy"
									aria-label={t("chatgptQuote.copy")}
									title={t("chatgptQuote.copy")}
									onClick={() => void copyQuote(quote)}
								>
									<ClipboardCopy />
								</Button>
								<Button
									type="button"
									variant="ghost"
									size="icon-xs"
									data-ui-action="chatgpt.quote.remove"
									aria-label={t("chatgptQuote.remove")}
									title={t("chatgptQuote.remove")}
									disabled={attaching === quote.id}
									onClick={() => removeChatGptQuote(quote.id)}
								>
									<X />
								</Button>
							</div>
						</div>
					))}
				</section>
			)}
			<div
				ref={slotRef}
				data-chatgpt-native-slot
				className="relative min-h-0 flex-1 overflow-hidden bg-white"
			>
				<div className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center gap-3 text-muted-foreground">
					<SiteIcon className="size-8 opacity-30" />
					<span className="text-xs">{siteName}</span>
				</div>
			</div>
		</div>
	);
}
