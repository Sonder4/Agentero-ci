import { commands } from "@/lib/core/bindings";
import { callApi } from "@/lib/core/ipc";
import { readJsonStorage, writeJsonStorage } from "@/lib/core/storage";
import { isTauri } from "@/lib/core/tauri";

/** Last computer name mobile access started with; the user's own choice. */
const BRIDGE_HOST_NAME_KEY = "agentero.bridgeHostName.v1";
export const FALLBACK_BRIDGE_HOST_NAME = "Agentero";

/**
 * A name that only describes the WebView, not the computer. The packaged app
 * serves its pages from `tauri.localhost`, which is what the old default
 * showed on the tablet.
 */
export function isPlaceholderHostName(
	name: string | null | undefined,
): boolean {
	const lower = (name ?? "").trim().toLowerCase();
	return (
		lower === "" ||
		lower === "localhost" ||
		lower.endsWith(".localhost") ||
		lower === "127.0.0.1" ||
		lower === "::1" ||
		lower === "[::1]" ||
		lower === "0.0.0.0"
	);
}

/**
 * The computer name mobile access uses, best source first: the name the
 * running Host already uses, the name the user saved last time, the system
 * host name, then the page host. Placeholders such as `tauri.localhost` are
 * skipped at every step so the tablet never shows them.
 */
export function resolveBridgeHostName(sources: {
	running?: string | null;
	saved?: string | null;
	system?: string | null;
	location?: string | null;
}): string {
	for (const candidate of [
		sources.running,
		sources.saved,
		sources.system,
		sources.location,
	]) {
		if (typeof candidate !== "string") continue;
		const name = candidate.trim();
		if (!isPlaceholderHostName(name)) return name;
	}
	return FALLBACK_BRIDGE_HOST_NAME;
}

export function readSavedBridgeHostName(): string | null {
	const saved = readJsonStorage<unknown>(BRIDGE_HOST_NAME_KEY, null);
	return typeof saved === "string" ? saved : null;
}

/** Remember a name the user started mobile access with; placeholders are not kept. */
export function saveBridgeHostName(name: string): void {
	const trimmed = name.trim();
	if (isPlaceholderHostName(trimmed)) return;
	writeJsonStorage(BRIDGE_HOST_NAME_KEY, trimmed);
}

/**
 * This computer's name from the OS, or `null`. Never throws: outside Tauri
 * (browser, vitest) or when the command fails, the caller keeps its fallback.
 */
export async function fetchSystemHostName(): Promise<string | null> {
	if (!isTauri()) return null;
	try {
		const name = await callApi(() => commands.systemHostName());
		return typeof name === "string" ? name : null;
	} catch {
		return null;
	}
}
