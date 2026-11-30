/** True when running inside a Tauri webview (not plain browser). */
export function isTauri(): boolean {
	return (
		typeof window !== "undefined" &&
		("__TAURI_INTERNALS__" in window || "__TAURI__" in window)
	);
}

/**
 * Best-effort desktop OS detection from the webview UA.
 * Mirrors the platform checks in `shortcuts.ts` / `reveal.ts`.
 */
export function getPlatformOS(): "macos" | "windows" | "linux" | "other" {
	if (typeof navigator === "undefined") return "other";
	const platform = navigator.platform ?? "";
	const ua = navigator.userAgent ?? "";
	if (/Mac|iPhone|iPad|iPod/.test(platform)) return "macos";
	if (/Win/.test(platform) || /Windows/.test(ua)) return "windows";
	if (/Linux|X11/.test(platform)) return "linux";
	return "other";
}

/**
 * True for WebKit webviews (macOS WKWebView, Linux WebKitGTK).
 *
 * Blink (WebView2 / Chrome / Edge) and Gecko both include an `AppleWebKit`
 * token in their UA, so the token alone is not enough: only treat a UA as
 * WebKit when it has no Chromium tokens. Used to gate rendering optimizations
 * whose cost/benefit differs by engine.
 */
export function isWebKitEngine(ua?: string): boolean {
	const userAgent =
		ua ?? (typeof navigator !== "undefined" ? navigator.userAgent : "");
	if (!/AppleWebKit/.test(userAgent)) return false;
	return !/(Chrome|Chromium|CriOS|Edg|OPR)\//.test(userAgent);
}

/**
 * macOS keeps native traffic lights via the Overlay title bar. Windows uses
 * custom caption buttons in frameless main windows; Linux keeps native frames.
 */
export function isMacOS(): boolean {
	return getPlatformOS() === "macos";
}

/** Windows desktop shell (user-PATH registry handling, terminal wording). */
export function isWindows(): boolean {
	return getPlatformOS() === "windows";
}

/** Phone/tablet app shell: iPhone/iPad (incl. iPadOS `MacIntel`) or Android. */
export function isMobileApp(): boolean {
	if (typeof window === "undefined" || typeof navigator === "undefined") {
		return false;
	}
	if (
		new URLSearchParams(window.location.search).get("mobilePreview") === "1"
	) {
		return true;
	}
	const platform = navigator.platform ?? "";
	const ua = navigator.userAgent ?? "";
	return (
		/iPhone|iPad|iPod/.test(platform) ||
		/iPhone|iPad|iPod|Android/.test(ua) ||
		(platform === "MacIntel" && navigator.maxTouchPoints > 1)
	);
}

export const TABLET_MIN_SHORT_EDGE_DP = 600;

/** Form factor stays the same when the window shrinks or the tablet rotates. */
export function isTabletWorkspace(): boolean {
	if (
		typeof window === "undefined" ||
		typeof navigator === "undefined" ||
		!/Android/.test(navigator.userAgent)
	)
		return false;
	if (new URLSearchParams(window.location.search).get("mobilePreview") === "1")
		return false;
	return (
		Math.min(window.screen.width, window.screen.height) >=
		TABLET_MIN_SHORT_EDGE_DP
	);
}
