import { type RefObject, useEffect, useState } from "react";

const IDLE_MS = 1800;

/**
 * Chrome that shows while the pointer moves or focus is inside `rootRef`, and
 * hides after a short idle. It stays while the pointer or focus is on an
 * element matching `chromeSelector`, or while a menu or popover is open.
 * Always shown when `enabled` is false.
 */
export function useAutoHideChrome(
	enabled: boolean,
	rootRef: RefObject<HTMLElement | null>,
	chromeSelector: string,
): boolean {
	const [shown, setShown] = useState(true);
	useEffect(() => {
		setShown(true);
		if (!enabled) return;
		const root = rootRef.current;
		if (!root) return;
		const hide = () => {
			const busy =
				root.querySelector(
					`:is(${chromeSelector}):hover, :is(${chromeSelector}):focus-within`,
				) || document.querySelector("[data-radix-popper-content-wrapper]");
			if (busy) {
				timer = window.setTimeout(hide, IDLE_MS);
				return;
			}
			setShown(false);
		};
		let timer = window.setTimeout(hide, IDLE_MS);
		const show = () => {
			setShown(true);
			window.clearTimeout(timer);
			timer = window.setTimeout(hide, IDLE_MS);
		};
		root.addEventListener("pointermove", show);
		root.addEventListener("pointerdown", show);
		root.addEventListener("focusin", show);
		root.addEventListener("focusout", show);
		return () => {
			window.clearTimeout(timer);
			root.removeEventListener("pointermove", show);
			root.removeEventListener("pointerdown", show);
			root.removeEventListener("focusin", show);
			root.removeEventListener("focusout", show);
		};
	}, [enabled, rootRef, chromeSelector]);
	return shown;
}
