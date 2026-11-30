import { isMobileApp } from "@/lib/core/tauri";

/**
 * Plugins are desktop-only: Android/iOS builds do not compile the plugin host
 * (no QuickJS runtime) and do not register plugin commands.
 */
export const pluginsSurfaceEnabled = !isMobileApp();
