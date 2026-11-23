import { ClipboardCopy, Paperclip, X } from "lucide-react";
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
import { useChatGptSidebarStore } from "@/hooks/use-app-stores";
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
import { notifyError } from "@/lib/core/notify";
import { cn } from "@/lib/core/utils";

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
	const { name: siteName, Icon: SiteIcon } = SITE_META[site];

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

	useEffect(() => {
		let cancelled = false;
		pendingUpdate.current = pendingUpdate.current
			.then(async () => {
				if (cancelled) return;
				if (!active) {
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
	}, [active, bounds, requestId, site]);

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
