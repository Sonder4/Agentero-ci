/** What the title bar's fullscreen button acts on for the active tab. */
export type FullscreenTarget = "pdf" | "writing" | null;

/**
 * Whether the fullscreen button is shown but greyed out.
 *
 * Only the tablet waits for the PDF viewer: it reads a paper fullscreen
 * through the viewer's handle, so until the viewer registers one the button
 * would do nothing. The desktop enters window fullscreen on its own and keeps
 * the button live as before. A writing project never waits.
 */
export function fullscreenButtonDisabled(
	target: FullscreenTarget,
	pdfReady: boolean,
	tablet: boolean,
): boolean {
	return tablet && target === "pdf" && !pdfReady;
}
