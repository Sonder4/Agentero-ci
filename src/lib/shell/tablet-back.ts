export const TABLET_BACK_EVENT = "agentero:android-back";
const surfaceEscapes = new WeakSet<KeyboardEvent>();

export function isTabletSurfaceEscape(event: KeyboardEvent): boolean {
	return surfaceEscapes.has(event);
}

type TabletBackActions = {
	dismissOverlay: () => boolean;
	closeRail: () => boolean;
	exitImmersive: () => boolean;
	goToParent: () => boolean;
};

export function handleTabletBack(actions: TabletBackActions): boolean {
	return (
		actions.dismissOverlay() ||
		actions.closeRail() ||
		actions.exitImmersive() ||
		actions.goToParent()
	);
}

/** Use the same Escape handling as the topmost open dialog or menu. */
export function dismissTabletFloatingSurface(): boolean {
	const surfaces = document.querySelectorAll<HTMLElement>(
		'[data-state="open"]:is([role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"]), [data-slot="popover-content"][data-state="open"], [role="menu"]:not([data-state])',
	);
	const top = surfaces.item(surfaces.length - 1);
	if (!top || top.hasAttribute("data-tablet-drawer")) return false;
	const event = new KeyboardEvent("keydown", {
		key: "Escape",
		bubbles: true,
		cancelable: true,
	});
	surfaceEscapes.add(event);
	top.dispatchEvent(event);
	return true;
}
