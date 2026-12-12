(() => {
	if (location.origin !== "https://chatgpt.com" || document.readyState !== "complete") {
		return false;
	}
	const main = document.querySelector("main");
	const composer = main?.querySelector('#prompt-textarea[contenteditable="true"]');
	const form = composer?.closest("form");
	if (!form || composer.textContent.trim() || composer.querySelector("img, input")) {
		return false;
	}
	if (document.querySelector('[role="dialog"], [data-state="open"][role="menu"]')) {
		return false;
	}
	if (form.querySelector('.composer-attachment-surface, [aria-busy="true"]')) {
		return false;
	}
	if ([...form.querySelectorAll('input[type="file"]')].some((input) => input.files?.length)) {
		return false;
	}
	const messages = main.querySelectorAll('[data-message-author-role], [data-conversation-role]');
	const lastRole = messages[messages.length - 1];
	return Boolean(
		(lastRole?.getAttribute("data-message-author-role") ?? lastRole?.getAttribute("data-conversation-role")) === "assistant" &&
		form.querySelector('[data-testid="send-button"], [data-testid="voice-mode-button"]') &&
		!main.querySelector('[data-testid="stop-button"], [data-testid="composer-stop-button"], [aria-label="Stop generating"], [aria-label="停止生成"]')
	);
})();
