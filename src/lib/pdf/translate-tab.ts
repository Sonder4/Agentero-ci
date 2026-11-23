/** Position page chrome in screen coordinates, independently of PDF zoom. */
type Box = { left: number; top: number; right: number; bottom: number };

/** Gap kept between the tab and an obstacle it is pushed below. */
const OBSTACLE_GAP = 4;

/**
 * `obstacle` is viewer chrome floating over the pages (the top-left outline /
 * references / figures group). When the tab would land on it — typically once
 * the page top scrolls under the viewport and the tab sticks to the viewport
 * corner — it moves just below the obstacle instead of sliding underneath.
 */
export function translateTabPlacement(
	page: Box,
	viewport: Box,
	button: { width: number; height: number },
	margin: { x: number; y: number },
	obstacle: Box | null = null,
): { x: number; y: number; visible: boolean } {
	const left = Math.max(page.left, viewport.left) + margin.x;
	let top = Math.max(page.top, viewport.top) + margin.y;
	if (
		obstacle &&
		left < obstacle.right &&
		left + button.width > obstacle.left &&
		top < obstacle.bottom &&
		top + button.height > obstacle.top
	) {
		top = obstacle.bottom + OBSTACLE_GAP;
	}
	const right = Math.min(page.right, viewport.right) - margin.x;
	const bottom = Math.min(page.bottom, viewport.bottom) - margin.y;
	return {
		x: left - page.left - margin.x,
		y: top - page.top - margin.y,
		visible: right - left >= button.width && bottom - top >= button.height,
	};
}
