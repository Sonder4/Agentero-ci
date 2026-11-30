// A 400 ms hold matches the tested tablet's native long-press timing.
// Use an 8 CSS-pixel slop because WebView reports pointer coordinates in CSS pixels.
export const TOUCH_HOLD_MS = 400;
export const TOUCH_SLOP_PX = 8;

export function isTouchMouseEvent(event: MouseEvent): boolean {
	return (
		("pointerType" in event && event.pointerType === "touch") ||
		(
			event as MouseEvent & {
				sourceCapabilities?: { firesTouchEvents: boolean };
			}
		).sourceCapabilities?.firesTouchEvents === true
	);
}

/** A hold that keeps following its finger until it lifts. */
export type TouchHoldDrag = {
	move(event: PointerEvent): void;
	end(): void;
};

export function watchTouchHold(
	element: HTMLElement,
	start: (event: PointerEvent) => (() => TouchHoldDrag | undefined) | undefined,
	onCancelActivation?: () => void,
): () => void {
	let press: PointerEvent | undefined;
	let timer: number | undefined;
	let drag: TouchHoldDrag | undefined;
	const reset = () => {
		window.clearTimeout(timer);
		press = undefined;
		const active = drag;
		drag = undefined;
		active?.end();
	};
	const down = (event: PointerEvent) => {
		if (event.pointerType !== "touch") return;
		if (!event.isPrimary) {
			if (press) onCancelActivation?.();
			reset();
			return;
		}
		reset();
		const hold = start(event);
		if (!hold) return;
		press = event;
		timer = window.setTimeout(() => {
			onCancelActivation?.();
			drag = hold();
		}, TOUCH_HOLD_MS);
	};
	const move = (event: PointerEvent) => {
		if (event.pointerId !== press?.pointerId) return;
		if (drag) {
			drag.move(event);
			return;
		}
		if (
			Math.hypot(event.clientX - press.clientX, event.clientY - press.clientY) >
			TOUCH_SLOP_PX
		) {
			onCancelActivation?.();
			reset();
		}
	};
	const up = (event: PointerEvent) => {
		if (event.pointerId !== press?.pointerId) return;
		if (event.type !== "pointerup") onCancelActivation?.();
		reset();
	};
	element.addEventListener("pointerdown", down, true);
	window.addEventListener("pointermove", move, true);
	window.addEventListener("pointerup", up, true);
	window.addEventListener("pointercancel", up, true);
	window.addEventListener("lostpointercapture", up, true);
	window.addEventListener("blur", reset);
	return () => {
		reset();
		element.removeEventListener("pointerdown", down, true);
		window.removeEventListener("pointermove", move, true);
		window.removeEventListener("pointerup", up, true);
		window.removeEventListener("pointercancel", up, true);
		window.removeEventListener("lostpointercapture", up, true);
		window.removeEventListener("blur", reset);
	};
}
