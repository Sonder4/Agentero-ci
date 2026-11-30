import { useSyncExternalStore } from "react";
import { PREFERENCE_STORAGE_KEYS } from "@/lib/core/preference-keys";
import { readJsonStorage, writeJsonStorage } from "@/lib/core/storage";

export const TABLET_FULLSCREEN_MODES = ["always", "reading", "off"] as const;
export type TabletFullscreenMode = (typeof TABLET_FULLSCREEN_MODES)[number];

const defaultMode: TabletFullscreenMode = "always";
const key = PREFERENCE_STORAGE_KEYS.tabletFullscreen;
const changeEvent = "agentero:frontend-preference-changed";

export function getTabletFullscreenMode(): TabletFullscreenMode {
	const mode = readJsonStorage<unknown>(key, null);
	return mode === "reading" || mode === "off" ? mode : defaultMode;
}

export function setTabletFullscreenMode(mode: TabletFullscreenMode): void {
	if (!writeJsonStorage(key, mode)) return;
	window.dispatchEvent(new CustomEvent(changeEvent, { detail: { key } }));
}

function subscribe(onChange: () => void): () => void {
	const onStorage = (event: StorageEvent) => {
		if (event.key === key || event.key === null) onChange();
	};
	const onPreference = (event: Event) => {
		if ((event as CustomEvent<{ key: string }>).detail?.key === key) onChange();
	};
	window.addEventListener("storage", onStorage);
	window.addEventListener(changeEvent, onPreference);
	return () => {
		window.removeEventListener("storage", onStorage);
		window.removeEventListener(changeEvent, onPreference);
	};
}

export function useTabletFullscreenMode(): TabletFullscreenMode {
	return useSyncExternalStore(
		subscribe,
		getTabletFullscreenMode,
		() => defaultMode,
	);
}

export function tabletFullscreenActive(
	mode: TabletFullscreenMode,
	reading: boolean,
): boolean {
	return mode === "always" || (mode === "reading" && reading);
}
