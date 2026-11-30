import { listen } from "@tauri-apps/api/event";

/** Transport carrying Bridge traffic; path is the kebab-case Rust PathKind. */
export type BridgeConnectionPath = {
	id?: string;
	direct: boolean;
	path: string;
	rttMs?: number;
};

const DIRECT_PATHS = new Set([
	"ipv6-direct",
	"ipv4-lan-direct",
	"ipv4-public-direct",
]);

export function connectionPath(
	path: string,
	rttMs?: number | null,
	id?: string,
): BridgeConnectionPath {
	return {
		id,
		direct: DIRECT_PATHS.has(path),
		path,
		rttMs: rttMs ?? undefined,
	};
}

/** Mobile bridge:path, emitted whenever the native client moves traffic to another path. */
export function listenBridgePath(
	handler: (path: BridgeConnectionPath) => void,
): Promise<() => void> {
	return listen<{ path: string; rttMs?: number | null }>(
		"bridge:path",
		(event) => handler(connectionPath(event.payload.path, event.payload.rttMs)),
	);
}
