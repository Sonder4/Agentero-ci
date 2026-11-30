import { isMobileApp, isTabletWorkspace } from "@/lib/core/tauri";
import { pluginsSurfaceEnabled } from "@/lib/plugins/visibility";

/**
 * The tablet has no local Agent, plugins, CLI or desktop integrations: it only
 * shows its own preferences plus the link to the paired computer.
 *
 * Translate is the tablet's own: `translate_text` and the reader's reflow run
 * on the tablet Host with the tablet's `settings.json`, so the engine, target
 * language and auto-translate switch must be set here, not on the computer.
 */
export const TABLET_SETTINGS_SECTIONS: ReadonlySet<string> = new Set([
	"general",
	"appearance",
	"activity",
	"translate",
	"computer-access",
	"doctor",
	"keyboard",
	"about",
]);

/**
 * Whether this device's settings can show `section`. The settings sidebar,
 * the pane loader and every "open settings" button use this one rule, so a
 * button never opens a section that is not there.
 *
 * - Tablet: only its own preferences (including translate); Agent, layout,
 *   … live on the paired computer.
 * - Phone: none. The phone shell has no settings screen (no sheet, and
 *   the native settings window has nothing to return to), so every
 *   section is set on the computer.
 * - Desktop: everything except the tablet-side link to a computer
 *   (`computer-access`; the desktop shares through `remote-access`), and
 *   `plugins` when the plugin surface is off.
 */
export function settingsSectionOnThisDevice(section: string): boolean {
	if (isTabletWorkspace()) return TABLET_SETTINGS_SECTIONS.has(section);
	if (isPhoneShell()) return false;
	if (section === "computer-access") return false;
	if (section === "plugins" && !pluginsSurfaceEnabled) return false;
	return true;
}

/**
 * The phone layout: a mobile build that is not the tablet workspace.
 *
 * iOS/iPadOS are not target platforms (Windows, Linux and Android only).
 * `isMobileApp` matches iPhone and iPad, but `isTabletWorkspace` needs an
 * Android user agent, so an iPad is treated as a phone for now.
 */
export function isPhoneShell(): boolean {
	return isMobileApp() && !isTabletWorkspace();
}
