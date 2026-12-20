// Runs at document start. Only a boolean leaves the page; the native host
// validates and remembers the route separately.
((site, origin) => {
	if (location.origin !== origin) return;

	const sites = {
		chatgpt: {
			home: "/",
			account: '#sidebar-profile-button, [data-testid="profile-button"], [data-testid="accounts-profile-button"]',
			editor: '#prompt-textarea, form[data-chatgpt-composer] [data-composer-markdown][contenteditable="true"]',
			composer: 'form[data-chatgpt-composer], form',
			controls: '#composer-submit-button, [data-testid="send-button"], [data-testid="voice-mode-button"], [data-testid="composer-plus-btn"], #composer-plus-btn',
			send: '[data-testid="send-button"], button[aria-label="Send prompt"], button[aria-label="Send message"]',
			busy: '[data-testid="stop-button"], .result-streaming, [data-message-streaming="true"]',
			user: '[data-conversation-role="user"], [data-message-author-role="user"]',
			reply: '[data-conversation-role="assistant"], [data-message-author-role="assistant"]',
			complete: '[data-testid="copy-turn-action-button"]',
			attachments: '.composer-attachment-surface, [data-testid*="attachment" i]',
			login: '[data-testid="login-button"], [data-testid="mobile-login-button"], a[href^="/auth/login"]',
		},
		claude: {
			home: "/new",
			account: '[data-testid="user-menu-button"], [data-testid="user-menu-trigger"], a[href^="/chat/"]',
			editor: '.ProseMirror[contenteditable="true"]',
			composer: 'fieldset',
			controls: '[data-testid="input-menu-plus"], button[aria-label="Send message" i], button[aria-label="Upload files" i]',
			send: 'button[aria-label="Send message" i], [data-testid="send-message-button"]',
			busy: '[data-is-streaming="true"], [data-testid="stop-response-button"]',
			user: '[data-testid="user-message"], .font-user-message',
			reply: '.font-claude-response, [data-testid="assistant-message"]',
			complete: '[data-testid="action-bar-copy"]',
			attachments: '[data-testid*="attachment" i], [data-testid*="file-thumbnail" i], [data-testid*="file-preview" i]',
			login: '[data-testid="login-with-google"], a[href^="/login"]',
		},
		gemini: {
			home: "/app",
			account: 'a[href^="https://accounts.google.com/SignOutOptions"], button[aria-label^="Google Account:"], [data-test-id="account-menu-button"]',
			editor: 'rich-textarea .ql-editor[contenteditable="true"]',
			composer: 'input-container, .input-area-container',
			controls: 'gem-icon-button.send-button, [data-test-id="send-button-container"], button[aria-label="Open upload file menu" i]',
			send: 'gem-icon-button.send-button button, [data-test-id="send-button-container"] button, button[aria-label="Send message" i]',
			busy: 'model-response[data-streaming="true"], .response-container.streaming, gem-icon-button.stop-button',
			user: 'user-query',
			reply: 'model-response',
			complete: '[data-test-id="copy-button"], [data-test-id="copy-response-button"], button[aria-label="Copy response" i]',
			attachments: 'file-preview, file-preview-container, user-uploaded-file, [data-test-id*="attachment" i], [data-test-id*="file-preview" i]',
			login: 'a[href^="https://accounts.google.com/ServiceLogin"], a[href^="https://accounts.google.com/signin"]',
		},
	};
	const page = sites[site];
	const stop = 'button:is([aria-label="Stop" i], [aria-label^="Stop response" i], [aria-label^="Stop generating" i], [aria-label^="Stop streaming" i], [mattooltip^="Stop response" i])';
	const retry = '[data-testid="regenerate-button"], [data-testid="retry-button"], button:is([aria-label="Retry" i], [aria-label="Regenerate" i], [aria-label="Try again" i])';
	const overlay = page.login + ', dialog[open], [role="alertdialog"], [role="dialog"][aria-modal="true"], input[type="password"], iframe[src*="challenge"], iframe[src*="captcha"]';
	const shown = (element) => element.getClientRects().length > 0 &&
		!element.closest('[hidden], [inert], [aria-hidden="true"]') &&
		getComputedStyle(element).visibility === "visible";
	const visible = (root, selector) => Array.from(root.querySelectorAll(selector)).filter(shown);
	const busy = () => {
		const active = visible(document, [page.busy, stop, '[aria-busy="true"]'].join(", ")).length > 0;
		if (active && pendingReply) pendingReply.sawBusy = true;
		return active;
	};
	const lastTurn = () => visible(document, [page.user, page.reply].join(", ")).at(-1);
	const bodyLength = (element) => element?.textContent?.trim().length ?? 0;
	const hasDraft = (editor) => Boolean((editor.value ?? editor.textContent).trim()) ||
		Boolean(editor.querySelector("img, svg, video, audio, object, iframe, canvas, math, [contenteditable=false], [data-mention]"));
	let pendingReply;
	let pendingDrop = false;
	let pendingNavigation;

	function trackSend() {
		const last = lastTurn();
		pendingReply = { last, length: bodyLength(last), sawBusy: false };
	}

	window.addEventListener("click", (event) => {
		const target = event.target;
		if (!(target instanceof Element)) return;
		if (target.closest([page.send, retry].join(", "))) trackSend();
		const link = target.closest("a[href]");
		if (link?.origin === origin && link.pathname !== location.pathname &&
			!link.target && !event.ctrlKey && !event.metaKey && !event.shiftKey && !event.altKey) {
			pendingNavigation = location.pathname;
		}
	}, true);

	window.addEventListener("keydown", (event) => {
		if (event.key !== "Enter" || event.shiftKey || event.isComposing || event.repeat) return;
		const editor = event.target instanceof Element && event.target.closest(page.editor);
		if (editor && hasDraft(editor)) trackSend();
	}, true);

	window.addEventListener("submit", (event) => {
		if (event.target instanceof Element && event.target.querySelector(page.editor)) trackSend();
	}, true);

	for (const name of ["drop", "paste"]) {
		window.addEventListener(name, (event) => {
			if (Array.from((event.dataTransfer ?? event.clipboardData)?.items ?? [])
				.some((item) => item.kind === "file")) pendingDrop = true;
		}, true);
	}

	function idle(url) {
		if (location.href !== url || document.readyState !== "complete" || !navigator.onLine || busy()) return false;
		if (pendingNavigation === location.pathname) return false;
		pendingNavigation = undefined;
		if (visible(document, page.account).length === 0 || visible(document, overlay).length > 0) return false;
		const editors = visible(document, page.editor).filter((editor) => editor.isContentEditable || editor.tagName === "TEXTAREA");
		if (editors.length !== 1) return false;
		const [editor] = editors;
		if (visible(document, '[contenteditable="true"], textarea').some((other) =>
			other !== editor && !editor.contains(other))) return false;
		const composer = editor.closest(page.composer);
		if (!composer || visible(composer, page.controls).length === 0 || editor.matches('[disabled], [readonly], [aria-disabled="true"]')) return false;

		const attachments = composer.querySelector([page.attachments, '[role="progressbar"]', 'img[src^="blob:"]', 'img[src^="data:"]'].join(", ")) ||
			Array.from(document.querySelectorAll('input[type="file"]')).some((input) => input.files?.length);
		if (attachments) {
			// The attachment has become observable. Its own markers now pin the view.
			pendingDrop = false;
			return false;
		}
		if (pendingDrop || hasDraft(editor)) return false;

		const last = lastTurn();
		// A mounted composer does not prove that the newest answer has loaded.
		// Conversation routes need a finished assistant turn in the active DOM.
		const hasReply = last?.matches(page.reply) && bodyLength(last) > 0 &&
			visible(document, page.complete).some((action) =>
				last.contains(action) ||
				last.compareDocumentPosition(action) & Node.DOCUMENT_POSITION_FOLLOWING);
		if (pendingReply) {
			if (!hasReply || !pendingReply.sawBusy) return false;
			pendingReply = undefined;
		}
		return location.pathname === page.home ? !last : Boolean(hasReply);
	}

	Object.defineProperty(globalThis, "__agenteroChatCanReclaim", { value: idle });
})
