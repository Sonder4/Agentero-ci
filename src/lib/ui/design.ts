import { useSyncExternalStore } from "react";
import { PREFERENCE_STORAGE_KEYS } from "@/lib/core/preference-keys";
import { readJsonStorage, writeJsonStorage } from "@/lib/core/storage";

/**
 * Interface design variant. `classic` is the original look; `refined` turns on
 * the `:root[data-design="refined"]` layer in index.css (role-based motion
 * curves, continuous corners, press feedback). Colors stay with the UI theme.
 */
export type DesignVariant = "classic" | "refined";

const KEY = PREFERENCE_STORAGE_KEYS.uiDesign;
const listeners = new Set<() => void>();

function read(): DesignVariant {
	return readJsonStorage<unknown>(KEY, "classic") === "refined"
		? "refined"
		: "classic";
}

function apply(): void {
	document.documentElement.dataset.design = read();
	for (const listener of listeners) listener();
}

export function setDesignVariant(next: DesignVariant): void {
	writeJsonStorage(KEY, next);
	apply();
}

/** Apply before first paint and follow changes from other windows. */
export function initDesignVariant(): void {
	if (typeof document === "undefined") return;
	apply();
	window.addEventListener("storage", (event) => {
		if (event.key === KEY) apply();
	});
	window.addEventListener("agentero:frontend-preference-changed", (event) => {
		if ((event as CustomEvent<{ key?: string }>).detail?.key === KEY) apply();
	});
}

function subscribe(listener: () => void): () => void {
	listeners.add(listener);
	return () => listeners.delete(listener);
}

export function useDesignVariant(): DesignVariant {
	return useSyncExternalStore(subscribe, read, () => "classic");
}
