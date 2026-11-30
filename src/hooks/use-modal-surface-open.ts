import { useSyncExternalStore } from "react";

import { useAnyModalOverlayOpen } from "@/hooks/use-overlay-registration";

/**
 * Modal surfaces rendered by Radix portals. Radix mounts portal content as
 * direct children of `document.body`, so watching body's own child list is
 * enough to notice a dialog opening or finishing its exit animation.
 */
const MODAL_SELECTOR =
	'body > [data-slot="dialog-overlay"], body > [role="alertdialog"]';

export function domModalOpen(): boolean {
	return (
		typeof document !== "undefined" &&
		document.querySelector(MODAL_SELECTOR) !== null
	);
}

function subscribeBodyChildren(onChange: () => void): () => void {
	if (typeof document === "undefined") return () => {};
	const observer = new MutationObserver(onChange);
	observer.observe(document.body, { childList: true });
	return () => observer.disconnect();
}

/**
 * True while any modal dialog is on screen — registered on the overlay stack
 * or simply present in the DOM (dialogs that never call
 * `useOverlayRegistration` still count).
 *
 * Native child webviews (the web-chat sidebar) are composited above the whole
 * HTML page, so no CSS z-index can put a dialog over them. Callers hide those
 * webviews while this returns true.
 */
export function useModalSurfaceOpen(): boolean {
	const registered = useAnyModalOverlayOpen();
	const inDom = useSyncExternalStore(
		subscribeBodyChildren,
		domModalOpen,
		() => false,
	);
	return registered || inDom;
}
