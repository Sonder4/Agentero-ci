import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
	type BridgeClientStatus,
	bridgeResume,
	bridgeStatus,
	listenBridgeStatus,
	listenPairPending,
	type PairPendingEvent,
} from "@/lib/bridge/client";
import { type BridgeConnectionPath, listenBridgePath } from "@/lib/bridge/path";
import { isTauri } from "@/lib/core/tauri";

export type BridgeStatusWithPath = BridgeClientStatus & {
	/** Transport of the live connection; absent until the first bridge:path. */
	path?: BridgeConnectionPath;
};

/** One `bridgeConnect` request, as handed out by expectComputer. */
export type ConnectRequest = {
	/** Order of the request: setConnectStatus drops a result from an older one. */
	readonly seq: number;
	/** Take the expected computer back when `bridgeConnect` rejects. */
	undo: () => void;
	/**
	 * No newer request was sent since this one. A result handed back to
	 * setConnectStatus does not change it; only a later expectComputer does.
	 * A request that is no longer the latest must not touch the screen: its
	 * result is dropped and a newer request's own result decides.
	 */
	isLatest: () => boolean;
	/**
	 * The `bridgeConnect` call ended (resolved, rejected or superseded).
	 * Until then a foreground check does not call `bridgeResume`.
	 */
	done: () => void;
};

/**
 * Subscribes to the native bridge status, resumes the saved pairing on
 * launch, and re-checks whenever the app returns to the foreground.
 */
export function useBridgeStatus() {
	const [status, setStatus] = useState<BridgeClientStatus>({
		connected: false,
		paired: false,
	});
	const [pairPending, setPairPending] = useState<PairPendingEvent | null>(null);
	const [path, setPath] = useState<BridgeConnectionPath | null>(null);
	// The number of status events received that carry an error. Not the
	// number of failures: one failed round sends two such events (the error,
	// then the disconnect that still carries it). A paired link repeats the
	// same `lastError` text on every reconnect, and an unpaired one stops on
	// it until the user pairs again, which can fail with the same text; only
	// this count can tell a new error event from an old value.
	const [errorSeq, setErrorSeq] = useState(0);
	// The computer the latest `bridgeConnect` targets. A link to another
	// computer that is shutting down can still send one last status; taking
	// its `serverId` would make the new computer look like the old one.
	const connectServerId = useRef<string | undefined>(undefined);
	// Bumped by each expectComputer / setConnectStatus; see expectComputer.
	const expectToken = useRef(0);
	// The newest request from expectComputer (see ConnectRequest.isLatest).
	const latestRequest = useRef(0);
	// Requests whose `bridgeConnect` call has not ended yet.
	const openRequests = useRef(new Set<number>());
	// False once unmounted: a late refreshStatus result is dropped.
	const mounted = useRef(true);
	// Bumped whenever a status event or a connect result reaches the screen.
	// refreshStatus drops its snapshot if this moved while the read was out:
	// the newer status wins over an older native snapshot.
	const statusSeq = useRef(0);
	useEffect(() => {
		mounted.current = true;
		return () => {
			mounted.current = false;
		};
	}, []);

	useEffect(() => {
		if (!isTauri()) return;
		let active = true;
		const unlisten: Array<() => void> = [];
		const onStatusEvent = (next: BridgeClientStatus) => {
			if (!active) return;
			const expected = connectServerId.current;
			if (
				!next.connected &&
				expected &&
				next.serverId &&
				next.serverId !== expected
			)
				return;
			statusSeq.current++;
			setStatus(next);
			// A verification code only means something while its request waits.
			// Drop it when the link connects or this request fails (denied, timed
			// out, relay lost). Cleared per event, not per value: a lingering old
			// `lastError` must not hide a new request's code, and a repeated
			// identical error must still clear it.
			if (next.connected || next.lastError) setPairPending(null);
			if (next.lastError) setErrorSeq((n) => n + 1);
		};
		const resume = async () => {
			try {
				const offs = await Promise.all([
					listenBridgeStatus(onStatusEvent),
					listenPairPending((next) => active && setPairPending(next)),
					listenBridgePath((next) => active && setPath(next)),
				]);
				if (!active) {
					for (const off of offs) off();
					return;
				}
				unlisten.push(...offs);
				// Same rule as the foreground check below.
				if (openRequests.current.size > 0) return;
				const next = await bridgeResume().catch(() => bridgeStatus());
				if (active) setStatus(next);
			} catch {
				// Keep the pairing screen usable when the native bridge is unavailable.
			}
		};
		void resume();

		const onVisible = () => {
			if (document.visibilityState !== "visible" || !active) return;
			// Keeps this check's IPC (`bridgeStatus`, `bridgeResume`) from running
			// alongside a `bridgeConnect` call; the native side is what really
			// serializes connect, resume and disconnect. The request's own events
			// and result follow anyway.
			if (openRequests.current.size > 0) return;
			void bridgeStatus()
				.then((next) => {
					if (active) setStatus(next);
					// A link that stopped on `needsRepair` waits for the user to
					// pair again; resuming it would only spin once more.
					if (active && next.paired && !next.connected && !next.needsRepair) {
						return bridgeResume().then((resumed) => {
							if (active) setStatus(resumed);
						});
					}
					return undefined;
				})
				.catch(() => undefined);
		};
		document.addEventListener("visibilitychange", onVisible);
		return () => {
			active = false;
			document.removeEventListener("visibilitychange", onVisible);
			for (const off of unlisten) off();
		};
	}, []);

	const connected = status.connected;
	useEffect(() => {
		if (!connected) setPath(null);
		// Also covers a connected status set directly (resume, foreground check).
		else setPairPending(null);
	}, [connected]);

	const clearPairPending = useCallback(() => setPairPending(null), []);
	// Called right before `bridgeConnect`, with the computer the pairing link
	// names. The native side starts the new link before `bridgeConnect`
	// returns, so the new computer's first event (often a fast relay failure)
	// can arrive first; it must not be taken for the old computer's.
	// `null` (a link without a readable computer) turns the filter off.
	//
	// Returns the request: its `seq` goes back with the result to
	// setConnectStatus, and its `undo` is for a `bridgeConnect` that rejects.
	// Then the native side runs what the stored profile says: a bad offer,
	// identity file or empty device name fails before it touches the current
	// link, which keeps running; a failure after it stopped that link (the
	// new profile could not be saved) starts the stored, paired computer
	// again, or else sends a disconnected status that names no computer.
	// Left on the new target, the filter would swallow the restored link's
	// real events. The
	// undo only applies while its own call is still the latest one, so a
	// newer request is never rolled back by an older failure: neither
	// A → B → C nor a repeated A → B → B, where the computer id alone
	// cannot tell the two requests apart.
	const expectComputer = useCallback(
		(serverId: string | null): ConnectRequest => {
			const previous = connectServerId.current;
			const seq = ++expectToken.current;
			latestRequest.current = seq;
			openRequests.current.add(seq);
			connectServerId.current = serverId ?? undefined;
			return {
				seq,
				undo: () => {
					if (expectToken.current === seq) connectServerId.current = previous;
				},
				isLatest: () => latestRequest.current === seq,
				done: () => {
					openRequests.current.delete(seq);
				},
			};
		},
		[],
	);
	// What callers set is a `bridgeConnect` result: confirm its computer so
	// late events from the previous one are ignored (see onStatusEvent).
	// A confirmed result also retires every undo handed out before it.
	//
	// Only the latest request's result counts. Requests B then C: the native
	// side serializes them, so the later one (C) takes effect last, but the
	// calls can return C first, B second; taking B's late result would point
	// the filter back at B and swallow C's first error.
	//
	// A result passed without its request (the sidebar's unpair) is always
	// taken, and retires every request still on its way: none of them is the
	// latest any more, so the pairing screen does not act on their results.
	const setConnectStatus = useCallback(
		(next: BridgeClientStatus, request?: ConnectRequest) => {
			if (request && request.seq !== expectToken.current) return;
			expectToken.current++;
			// Request numbers start at 1: 0 is none of them.
			if (!request) latestRequest.current = 0;
			connectServerId.current = next.serverId;
			statusSeq.current++;
			setStatus(next);
		},
		[],
	);
	// Reads the native status back into the screen after a `bridgeConnect`
	// that rejected. The native side may have restarted the stored computer
	// (or reported the link down) while the filter still pointed at the new
	// one, so that event was dropped; without this read the screen keeps the
	// status from before the request until the restarted link reports again.
	// Only the status is taken: unlike setConnectStatus it neither confirms
	// a computer nor retires a request still on its way. A status event or
	// connect result that lands while the read is out is newer than the
	// snapshot, so the snapshot is dropped (see statusSeq).
	const refreshStatus = useCallback(async () => {
		if (!isTauri()) return;
		const seq = statusSeq.current;
		try {
			const next = await bridgeStatus();
			if (mounted.current && statusSeq.current === seq) setStatus(next);
		} catch {
			// Keep the last known status; the next event or check corrects it.
		}
	}, []);
	const withPath = useMemo<BridgeStatusWithPath>(
		() => (connected && path ? { ...status, path } : status),
		[status, connected, path],
	);

	// `paired` is not a reason to hide the code: it says a pairing profile is
	// stored, which stays true while the user pairs another computer or
	// re-pairs after being revoked.
	return {
		status: withPath,
		setStatus: setConnectStatus,
		refreshStatus,
		expectComputer,
		pairPending: connected ? null : pairPending,
		clearPairPending,
		errorSeq,
	};
}
