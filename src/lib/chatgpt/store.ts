import { createStore } from "zustand/vanilla";

export type ChatGptQuote = { id: number; text: string; source?: string };

/** Web chat sites hosted in the right rail (one shared WebView profile). */
export const CHAT_SITES = ["chatgpt", "claude", "gemini"] as const;
export type ChatSite = (typeof CHAT_SITES)[number];

const CHAT_SITE_KEY = "agentero.chatSite.v1";

export function isChatSite(value: unknown): value is ChatSite {
	return (
		typeof value === "string" &&
		(CHAT_SITES as readonly string[]).includes(value)
	);
}

function initialChatSite(): ChatSite {
	try {
		const saved = globalThis.localStorage?.getItem(CHAT_SITE_KEY);
		return isChatSite(saved) ? saved : "chatgpt";
	} catch {
		return "chatgpt";
	}
}

type ChatGptSidebarState = {
	requestId: number;
	pendingPrompt: string | null;
	quotes: ChatGptQuote[];
	/** Site shown in the rail; quotes attach only on ChatGPT. */
	site: ChatSite;
};

export const chatGptSidebarStore = createStore<ChatGptSidebarState>(() => ({
	requestId: 0,
	pendingPrompt: null,
	quotes: [],
	site: initialChatSite(),
}));

let nextQuoteId = 0;

export function addChatGptQuote(quote: Omit<ChatGptQuote, "id">): void {
	chatGptSidebarStore.setState(({ quotes }) => {
		if (
			quotes.some(
				(item) => item.text === quote.text && item.source === quote.source,
			)
		)
			return { quotes };
		return { quotes: [...quotes, { ...quote, id: ++nextQuoteId }] };
	});
}

export function removeChatGptQuote(id: number): void {
	chatGptSidebarStore.setState(({ quotes }) => ({
		quotes: quotes.filter((quote) => quote.id !== id),
	}));
}

export function setChatSite(site: ChatSite): void {
	if (chatGptSidebarStore.getState().site === site) return;
	chatGptSidebarStore.setState({ site });
	try {
		globalThis.localStorage?.setItem(CHAT_SITE_KEY, site);
	} catch {
		// Storage unavailable: keep the in-memory choice for this session.
	}
}

export function requestChatGptSidebar(
	prompt?: string,
	site?: ChatSite,
): number {
	if (site) setChatSite(site);
	const requestId = chatGptSidebarStore.getState().requestId + 1;
	chatGptSidebarStore.setState({
		requestId,
		pendingPrompt: prompt?.trim() || null,
	});
	return requestId;
}

export function consumeChatGptSidebarRequest(requestId: number): void {
	chatGptSidebarStore.setState((state) =>
		state.requestId === requestId ? { pendingPrompt: null } : state,
	);
}
