// @vitest-environment happy-dom
// useBridgeStatus: a pairing code must survive a stored profile (`paired`),
// and every failure must clear it, even when the error text repeats.
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

type Status = {
	connected: boolean;
	paired: boolean;
	serverId?: string;
	lastError?: string;
};
type Pending = { requestId: string; verificationCode: string };

const h = vi.hoisted(() => ({
	status: null as ((s: Status) => void) | null,
	pending: null as ((p: Pending) => void) | null,
	resume: vi.fn(),
	snapshot: vi.fn(),
}));

vi.mock("@/lib/core/tauri", async (original) => ({
	...(await original<typeof import("@/lib/core/tauri")>()),
	isTauri: () => true,
}));
vi.mock("@/lib/bridge/client", () => ({
	listenBridgeStatus: async (fn: (s: Status) => void) => {
		h.status = fn;
		return () => {
			h.status = null;
		};
	},
	listenPairPending: async (fn: (p: Pending) => void) => {
		h.pending = fn;
		return () => {
			h.pending = null;
		};
	},
	bridgeResume: h.resume,
	bridgeStatus: h.snapshot,
}));
vi.mock("@/lib/bridge/path", () => ({
	listenBridgePath: async () => () => undefined,
}));

import { useBridgeStatus } from "@/components/mobile/hooks/use-bridge-status";

globalThis.IS_REACT_ACT_ENVIRONMENT = true;

const PENDING = { requestId: "pair_2", verificationCode: "771-204" };
let latest: ReturnType<typeof useBridgeStatus>;
let container: HTMLDivElement;
let root: Root;

function Probe() {
	latest = useBridgeStatus();
	return null;
}

async function flush() {
	await act(async () => {
		for (let i = 0; i < 5; i++) await Promise.resolve();
	});
}

async function emitStatus(next: Status) {
	await act(async () => h.status?.(next));
}

beforeEach(async () => {
	// A profile for another computer is already stored: paired, not connected.
	h.resume.mockReset().mockResolvedValue({
		connected: false,
		paired: true,
		serverId: "desk-1",
	});
	h.snapshot.mockReset().mockResolvedValue({
		connected: false,
		paired: true,
		serverId: "desk-1",
	});
	container = document.createElement("div");
	document.body.append(container);
	root = createRoot(container);
	await act(async () => root.render(createElement(Probe)));
	await flush();
});

afterEach(async () => {
	await act(async () => root.unmount());
	container.remove();
});

describe("useBridgeStatus pairing code", () => {
	it("shows a new code while an old pairing profile is stored", async () => {
		expect(latest.status.paired).toBe(true);
		await act(async () => h.pending?.(PENDING));
		expect(latest.pairPending).toEqual(PENDING);

		// The new request's own status churn (still paired, not connected).
		await emitStatus({ connected: false, paired: true, serverId: "desk-2" });
		expect(latest.pairPending).toEqual(PENDING);
	});

	it("drops the code once connected", async () => {
		await act(async () => h.pending?.(PENDING));
		await emitStatus({ connected: true, paired: true, serverId: "desk-2" });
		expect(latest.pairPending).toBeNull();
	});

	it("drops the code on each failure, even with the same error text", async () => {
		const denied = {
			connected: false,
			paired: true,
			serverId: "desk-2",
			lastError: "Pairing was not approved",
		};
		await act(async () => h.pending?.(PENDING));
		await emitStatus(denied);
		expect(latest.pairPending).toBeNull();
		const firstSeq = latest.errorSeq;
		expect(firstSeq).toBeGreaterThan(0);

		// Retry: a new code arrives, then the identical error again.
		await act(async () => h.pending?.({ ...PENDING, requestId: "pair_3" }));
		expect(latest.pairPending?.requestId).toBe("pair_3");
		await emitStatus({ ...denied });
		expect(latest.pairPending).toBeNull();
		expect(latest.errorSeq).toBe(firstSeq + 1);
	});
});

describe("useBridgeStatus computer switch", () => {
	it("ignores a late disconnect from the computer it switched away from", async () => {
		// The new `bridgeConnect` targets desk-2.
		await act(async () =>
			latest.setStatus({ connected: false, paired: false, serverId: "desk-2" }),
		);
		expect(latest.status.serverId).toBe("desk-2");

		// desk-1's link, shutting down, still sends one last status.
		await emitStatus({ connected: false, paired: true, serverId: "desk-1" });
		expect(latest.status.serverId).toBe("desk-2");
		expect(latest.status.paired).toBe(false);

		// desk-2's own events still land.
		await emitStatus({ connected: true, paired: true, serverId: "desk-2" });
		expect(latest.status.connected).toBe(true);
	});

	it("takes the new computer's first error before bridgeConnect returns", async () => {
		// Connected to desk-1 earlier in this session.
		await act(async () =>
			latest.setStatus({ connected: true, paired: true, serverId: "desk-1" }),
		);
		await emitStatus({ connected: false, paired: true, serverId: "desk-1" });

		// Pairing desk-2: the target is known before the call is sent.
		await act(async () => latest.expectComputer("desk-2"));
		await act(async () => h.pending?.(PENDING));
		const before = latest.errorSeq;

		// desk-2's relay fails before `bridgeConnect` resolves.
		await emitStatus({
			connected: false,
			paired: false,
			serverId: "desk-2",
			lastError: "dns error",
		});
		expect(latest.errorSeq).toBe(before + 1);
		expect(latest.pairPending).toBeNull();
		expect(latest.status.serverId).toBe("desk-2");
	});

	it("follows the current computer again after a request fails early", async () => {
		await act(async () =>
			latest.setStatus({ connected: true, paired: true, serverId: "desk-1" }),
		);
		const seq = latest.errorSeq;
		// bridgeConnect(desk-2) rejects before the native side touched desk-1.
		let undo: () => void = () => {};
		await act(async () => {
			undo = latest.expectComputer("desk-2").undo;
		});
		await act(async () => undo());

		// desk-1 really drops later: the pane must see it.
		await emitStatus({ connected: false, paired: true, serverId: "desk-1" });
		expect(latest.status.connected).toBe(false);
		expect(latest.status.serverId).toBe("desk-1");
		// No error event arrived, so the error count did not move.
		expect(latest.errorSeq).toBe(seq);
	});

	it("never rolls back a newer request when an older one fails", async () => {
		await act(async () =>
			latest.setStatus({ connected: true, paired: true, serverId: "desk-1" }),
		);
		let undoB: () => void = () => {};
		await act(async () => {
			undoB = latest.expectComputer("desk-2").undo;
			latest.expectComputer("desk-3");
		});
		await act(async () => undoB());

		// Still filtering for desk-3: desk-1's late status is ignored.
		await emitStatus({ connected: false, paired: true, serverId: "desk-1" });
		expect(latest.status.connected).toBe(true);
		expect(latest.status.serverId).toBe("desk-1");
	});

	it("keeps a repeated request to the same computer when the first fails", async () => {
		await act(async () =>
			latest.setStatus({ connected: true, paired: true, serverId: "desk-1" }),
		);
		// desk-1 → desk-2, then desk-2 again before the first call returns.
		let undoFirst: () => void = () => {};
		await act(async () => {
			undoFirst = latest.expectComputer("desk-2").undo;
			latest.expectComputer("desk-2");
		});
		await act(async () => undoFirst());

		// Still expecting desk-2: desk-1's late status stays filtered out …
		await emitStatus({ connected: false, paired: true, serverId: "desk-1" });
		expect(latest.status.connected).toBe(true);
		expect(latest.status.serverId).toBe("desk-1");
		// … and the second request's fast failure reaches the status.
		await emitStatus({ connected: false, paired: true, serverId: "desk-2" });
		expect(latest.status.connected).toBe(false);
		expect(latest.status.serverId).toBe("desk-2");
	});

	it("filters nothing while no computer is expected", async () => {
		await act(async () => latest.expectComputer(null));
		await emitStatus({ connected: false, paired: true, serverId: "desk-9" });
		expect(latest.status.serverId).toBe("desk-9");
	});
});

describe("useBridgeStatus connect results", () => {
	it("retires an earlier undo once a result is confirmed", async () => {
		await act(async () =>
			latest.setStatus({ connected: true, paired: true, serverId: "desk-1" }),
		);
		let undo: () => void = () => {};
		await act(async () => {
			const request = latest.expectComputer("desk-2");
			undo = request.undo;
			latest.setStatus(
				{ connected: false, paired: true, serverId: "desk-2" },
				request,
			);
		});
		// A stale undo after the confirmed result: the target stays desk-2.
		await act(async () => undo());
		await emitStatus({ connected: false, paired: true, serverId: "desk-1" });
		expect(latest.status.serverId).toBe("desk-2");
		expect(latest.status.paired).toBe(true);
	});

	it("keeps the newer request when the older result returns last", async () => {
		await act(async () =>
			latest.setStatus({ connected: true, paired: true, serverId: "desk-1" }),
		);
		await act(async () => {
			const b = latest.expectComputer("desk-2");
			const c = latest.expectComputer("desk-3");
			// C returns first, B after it.
			latest.setStatus(
				{ connected: false, paired: true, serverId: "desk-3" },
				c,
			);
			latest.setStatus(
				{ connected: false, paired: true, serverId: "desk-2" },
				b,
			);
		});
		expect(latest.status.serverId).toBe("desk-3");

		// The target is still C: B's late status is filtered out ...
		await emitStatus({ connected: false, paired: false, serverId: "desk-2" });
		expect(latest.status.serverId).toBe("desk-3");
		expect(latest.status.paired).toBe(true);
		// ... and C's first error lands.
		const before = latest.errorSeq;
		await emitStatus({
			connected: false,
			paired: true,
			serverId: "desk-3",
			lastError: "dns error",
		});
		expect(latest.errorSeq).toBe(before + 1);
		expect(latest.status.lastError).toBe("dns error");
	});

	it("drops an older result that returns while a newer request waits", async () => {
		await act(async () =>
			latest.setStatus({ connected: true, paired: true, serverId: "desk-1" }),
		);
		await act(async () => {
			const b = latest.expectComputer("desk-2");
			latest.expectComputer("desk-3");
			latest.setStatus(
				{ connected: false, paired: true, serverId: "desk-2" },
				b,
			);
		});
		expect(latest.status.serverId).toBe("desk-1");
		// Still expecting desk-3.
		await emitStatus({ connected: false, paired: true, serverId: "desk-3" });
		expect(latest.status.serverId).toBe("desk-3");
	});

	it("always takes a result passed without its request", async () => {
		await act(async () => {
			latest.expectComputer("desk-2");
			latest.setStatus({ connected: false, paired: false });
		});
		expect(latest.status.paired).toBe(false);
		expect(latest.status.serverId).toBeUndefined();
	});
});

async function returnToForeground() {
	Object.defineProperty(document, "visibilityState", {
		configurable: true,
		get: () => "visible",
	});
	await act(async () => document.dispatchEvent(new Event("visibilitychange")));
	await flush();
}

describe("useBridgeStatus request lifetime", () => {
	it("keeps an unpair over a result that arrives after it", async () => {
		let request: ReturnType<typeof latest.expectComputer> | null = null;
		await act(async () => {
			request = latest.expectComputer("desk-2");
		});
		// Unpair: a result with no request.
		await act(async () =>
			latest.setStatus({ connected: false, paired: false }),
		);
		// The pairing request's own result comes back afterwards.
		await act(async () =>
			latest.setStatus(
				{ connected: true, paired: true, serverId: "desk-2" },
				request ?? undefined,
			),
		);
		expect(latest.status.connected).toBe(false);
		expect(latest.status.paired).toBe(false);
	});

	it("tells the newest request apart, also after its result", async () => {
		await act(async () => {
			const b = latest.expectComputer("desk-2");
			const c = latest.expectComputer("desk-3");
			expect(b.isLatest()).toBe(false);
			expect(c.isLatest()).toBe(true);
			latest.setStatus(
				{ connected: false, paired: true, serverId: "desk-3" },
				c,
			);
			expect(c.isLatest()).toBe(true);
		});
	});

	it("does not resume from the foreground while a connect is on its way", async () => {
		let request: ReturnType<typeof latest.expectComputer> | null = null;
		await act(async () => {
			request = latest.expectComputer("desk-2");
		});
		h.resume.mockClear();
		h.snapshot.mockClear();

		// Back from the computer (confirming the code) before bridgeConnect ends.
		await returnToForeground();
		expect(h.resume).not.toHaveBeenCalled();
		expect(h.snapshot).not.toHaveBeenCalled();

		// Once the call ended, the foreground check resumes the stored pairing.
		await act(async () => request?.done());
		await returnToForeground();
		expect(h.snapshot).toHaveBeenCalledOnce();
		expect(h.resume).toHaveBeenCalledOnce();
	});
});

describe("useBridgeStatus refreshStatus", () => {
	it("takes the native status without retiring a request on its way", async () => {
		const request = latest.expectComputer("desk-2");
		// The native side put the stored computer back after a failed connect.
		h.snapshot.mockResolvedValueOnce({
			connected: true,
			paired: true,
			serverId: "desk-1",
		});
		await act(async () => latest.refreshStatus());
		expect(latest.status).toMatchObject({
			connected: true,
			paired: true,
			serverId: "desk-1",
		});
		expect(request.isLatest()).toBe(true);
		request.done();
	});

	it("keeps the last status when the read fails", async () => {
		await emitStatus({ connected: true, paired: true, serverId: "desk-1" });
		h.snapshot.mockRejectedValueOnce(new Error("bridge unavailable"));
		await act(async () => latest.refreshStatus());
		expect(latest.status.connected).toBe(true);
	});

	function deferSnapshot() {
		let resolve: (s: Status) => void = () => {};
		h.snapshot.mockImplementationOnce(
			() =>
				new Promise<Status>((r) => {
					resolve = r;
				}),
		);
		return (s: Status) => resolve(s);
	}

	it("drops a snapshot that returns after a newer status event", async () => {
		const answer = deferSnapshot();
		let read: Promise<void> = Promise.resolve();
		await act(async () => {
			read = latest.refreshStatus();
		});
		// The link connects while the read is still out.
		await emitStatus({ connected: true, paired: true, serverId: "desk-1" });
		await act(async () => {
			answer({ connected: false, paired: true, serverId: "desk-1" });
			await read;
		});
		expect(latest.status.connected).toBe(true);
	});

	it("drops a snapshot when a connect result lands while it is out", async () => {
		const answer = deferSnapshot();
		let read: Promise<void> = Promise.resolve();
		await act(async () => {
			read = latest.refreshStatus();
		});
		await act(async () =>
			latest.setStatus({ connected: false, paired: false, serverId: "desk-2" }),
		);
		await act(async () => {
			answer({ connected: true, paired: true, serverId: "desk-1" });
			await read;
		});
		expect(latest.status).toMatchObject({
			connected: false,
			paired: false,
			serverId: "desk-2",
		});
	});
});

describe("useBridgeStatus unpair and launch", () => {
	it("retires a request on its way when the pairing is removed", () => {
		const request = latest.expectComputer("desk-2");
		expect(request.isLatest()).toBe(true);
		act(() => latest.setStatus({ connected: false, paired: false }));
		expect(request.isLatest()).toBe(false);
		request.done();
	});

	it("skips the launch resume while a connect is already on its way", async () => {
		await act(async () => root.unmount());
		h.resume.mockClear();
		h.snapshot.mockClear();
		root = createRoot(container);
		act(() => root.render(createElement(Probe)));
		// Before the listeners are up and the launch resume would run.
		const request = latest.expectComputer("desk-2");
		await flush();
		expect(h.resume).not.toHaveBeenCalled();
		expect(h.snapshot).not.toHaveBeenCalled();
		request.done();
	});
});
