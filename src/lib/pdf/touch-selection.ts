import type { TouchHoldDrag } from "@/lib/ui/touch-hold";

/** The source selection bands painted by `PdfTextSelectionLayer`. */
const WORD_BAND = ".pdf-live-selection-band[data-source-sentence]";
const PAGE = "[data-pdf-page-pointer]";
/** Chromium always treats pointer 1 as the active mouse. */
const MOUSE_POINTER_ID = 1;

type Edge = "start" | "end";

function mouse(
	target: Element,
	type: "pointerdown" | "pointermove" | "pointerup",
	x: number,
	y: number,
) {
	target.dispatchEvent(
		new PointerEvent(type, {
			bubbles: true,
			cancelable: true,
			composed: true,
			pointerId: MOUSE_POINTER_ID,
			pointerType: "mouse",
			isPrimary: true,
			button: type === "pointermove" ? -1 : 0,
			buttons: type === "pointerup" ? 0 : 1,
			clientX: x,
			clientY: y,
		}),
	);
}

/**
 * Selects the held word, then extends it while the same finger keeps dragging.
 *
 * EmbedPDF only starts a range from a mouse-style drag, so the extension is
 * replayed as one: press at the far end of the word, then follow the finger.
 * The engine, the highlight and the selection menu behave as on desktop,
 * including selections that continue onto another page.
 */
export function startTouchWordSelection({
	host,
	page,
	target,
	x,
	y,
}: {
	host: HTMLElement;
	page: HTMLElement;
	target: Element;
	x: number;
	y: number;
}): TouchHoldDrag {
	page.dispatchEvent(new MouseEvent("dblclick", { clientX: x, clientY: y }));

	let word: { first: DOMRect; last: DOMRect } | undefined;
	let anchored: Edge | undefined;
	let pointer: { target: Element; x: number; y: number } | undefined;

	const measureWord = () => {
		const bands = page.querySelectorAll(WORD_BAND);
		const first = bands[0]?.getBoundingClientRect();
		const last = bands[bands.length - 1]?.getBoundingClientRect();
		return first && last ? { first, last } : undefined;
	};

	return {
		move(event) {
			const { clientX, clientY } = event;
			word ??= measureWord();
			if (!word) return;
			const { first, last } = word;
			const before =
				clientY < first.top ||
				(clientY <= first.bottom && clientX < first.left);
			const after =
				clientY > last.bottom || (clientY >= last.top && clientX > last.right);
			// The anchor is the end of the word the finger is moving away from.
			const edge: Edge | undefined = after
				? "start"
				: before
					? "end"
					: anchored;
			if (!edge) return;
			if (edge !== anchored) {
				const rect = edge === "start" ? first : last;
				const anchorTarget = target.isConnected ? target : page;
				mouse(
					anchorTarget,
					"pointerdown",
					edge === "start" ? rect.left + 1 : rect.right - 1,
					rect.top + rect.height / 2,
				);
				anchored = edge;
			}
			const hit = host.ownerDocument.elementFromPoint(clientX, clientY);
			if (!hit || !host.contains(hit) || !hit.closest(PAGE)) return;
			pointer = { target: hit, x: clientX, y: clientY };
			mouse(hit, "pointermove", clientX, clientY);
		},
		end() {
			if (!anchored) return;
			anchored = undefined;
			const last = pointer?.target.isConnected ? pointer.target : page;
			mouse(last, "pointerup", pointer?.x ?? x, pointer?.y ?? y);
		},
	};
}
