/**
 * Window fullscreen shared by F11 (Windows) and immersive reading (desktop).
 */

import { errorText } from "@/lib/core/error";
import { logger } from "@/lib/core/logger";
import { notifyError } from "@/lib/core/notify";
import { isMobileApp, isTauri, isWindows } from "@/lib/core/tauri";

// Each webview runs in its own window. Only restore decorations we removed.
let restoreDecorations = false;

/** Toggle Tauri `setFullscreen` on the focused window (no-op off Windows). */
export async function toggleBorderlessFullscreen(): Promise<void> {
	if (!isTauri() || !isWindows()) return;
	const current = await readBorderlessFullscreen();
	await setBorderlessFullscreen(!current);
}

/** Current window fullscreen flag. False outside the desktop shell. */
export async function readBorderlessFullscreen(): Promise<boolean> {
	if (!isTauri() || isMobileApp()) return false;
	try {
		const { getCurrentWindow } = await import("@tauri-apps/api/window");
		return await getCurrentWindow().isFullscreen();
	} catch (error) {
		logger.warn("read borderless fullscreen failed", {
			error: errorText(error),
		});
		return false;
	}
}

/**
 * Set window fullscreen on every desktop platform. Immersive reading uses
 * this; F11 stays Windows-only via {@link toggleBorderlessFullscreen}.
 *
 * Mobile shells have no window fullscreen API (Tauri rejects the call); the
 * tablet hides system bars through `use-android-tablet-window` instead, so
 * this is a successful no-op there.
 */
export async function setBorderlessFullscreen(next: boolean): Promise<boolean> {
	if (!isTauri() || isMobileApp()) return true;
	try {
		const { getCurrentWindow } = await import("@tauri-apps/api/window");
		const win = getCurrentWindow();
		const current = await win.isFullscreen();
		if (next && isWindows() && (await win.isDecorated())) {
			await win.setDecorations(false);
			restoreDecorations = true;
		}
		try {
			if (current !== next) await win.setFullscreen(next);
		} catch (error) {
			if (next && restoreDecorations) {
				await win.setDecorations(true);
				restoreDecorations = false;
			}
			throw error;
		}
		// On macOS the native fullscreen transition completes asynchronously.
		// The resize listener observes its eventual state.
		if (!next && restoreDecorations) {
			await win.setDecorations(true);
			restoreDecorations = false;
		}
		return true;
	} catch (error) {
		logger.warn("set borderless fullscreen failed", {
			error: errorText(error),
		});
		notifyError(errorText(error));
		return false;
	}
}
