// @vitest-environment happy-dom
// Two pairing requests in flight (the scanner reports two codes before it
// closes): the older one returning last must not touch the screen. The hook
// drops its result; the pairing screen must not leave, report a failure,
// close the progress toast or re-enable its buttons for it either.
import { act, createElement, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

type ScanCallback = (
	result: { getText: () => string } | undefined,
	error: unknown,
	controls: { stop: () => void },
) => void;

const h = vi.hoisted(() => ({
	bridgeConnect: vi.fn(),
	toastDismiss: vi.fn(),
	scan: null as ScanCallback | null,
}));

vi.mock("@zxing/browser", () => ({
	BrowserQRCodeReader: class {
		decodeFromConstraints(
			_constraints: unknown,
			_video: unknown,
			cb: ScanCallback,
		) {
			h.scan = cb;
			return Promise.resolve({ stop: () => undefined });
		}
	},
}));
vi.mock("sonner", () => ({
	toast: Object.assign(vi.fn(), {
		info: vi.fn(),
		loading: vi.fn(),
		success: vi.fn(),
		dismiss: h.toastDismiss,
	}),
}));
vi.mock("@/lib/bridge/client", () => ({
	bridgeConnect: h.bridgeConnect,
	listenBridgeProgress: async () => () => undefined,
}));
vi.mock("@/lib/core/logger", () => ({
	logger: { warn: vi.fn(), info: vi.fn(), error: vi.fn(), debug: vi.fn() },
}));
vi.mock("react-i18next", async (original) => ({
	...(await original<typeof import("react-i18next")>()),
	useTranslation: () => ({ t: (key: string) => key }),
}));
vi.mock("@/components/ui/dialog", async () => {
	const { createElement: el } = await import("react");
	const box = ({ children }: { children?: ReactNode }) =>
		el("div", null, children);
	return {
		Dialog: ({ open, children }: { open: boolean; children?: ReactNode }) =>
			open ? el("div", null, children) : null,
		DialogContent: box,
		DialogFooter: box,
		DialogHeader: box,
		DialogTitle: box,
	};
});

import { MobilePairing } from "@/components/mobile/mobile-pairing";

globalThis.IS_REACT_ACT_ENVIRONMENT = true;

const offer = (serverId: string) =>
	`agentero://pair#offer=${btoa(JSON.stringify({ v: 1, serverId })).replace(/=+$/, "")}`;

type Request = {
	seq: number;
	undo: ReturnType<typeof vi.fn>;
	isLatest: () => boolean;
	done: ReturnType<typeof vi.fn>;
};

let container: HTMLDivElement;
let root: Root;
let newest = 0;
let requests: Request[] = [];
const expectComputer = vi.fn((_serverId: string | null) => {
	const seq = ++newest;
	const request: Request = {
		seq,
		undo: vi.fn(),
		isLatest: () => newest === seq,
		done: vi.fn(),
	};
	requests.push(request);
	return request;
});
const onStatus = vi.fn();
const onDone = vi.fn();
const onFailed = vi.fn();

function deferred<T>() {
	let resolve!: (value: T) => void;
	let reject!: (cause: unknown) => void;
	const promise = new Promise<T>((res, rej) => {
		resolve = res;
		reject = rej;
	});
	return { promise, resolve, reject };
}

async function flush() {
	await act(async () => {
		for (let i = 0; i < 5; i++) await Promise.resolve();
	});
}

function scanButton() {
	const button = container.querySelector<HTMLButtonElement>(
		'[data-ui-action="bridge.pair.scan"]',
	);
	expect(button).not.toBeNull();
	return button as HTMLButtonElement;
}

/** Mounts the screen and sends B (desk-2), then C (desk-3), both unanswered. */
async function sendTwoRequests() {
	const b = deferred<unknown>();
	const c = deferred<unknown>();
	h.bridgeConnect.mockReturnValueOnce(b.promise).mockReturnValueOnce(c.promise);
	await act(async () =>
		root.render(
			createElement(MobilePairing, {
				status: { connected: true, paired: true, serverId: "desk-1" },
				pending: null,
				initialOffer: null,
				onStatus,
				onDone,
				onFailed,
				onExpectComputer: expectComputer,
			}),
		),
	);
	await act(async () => scanButton().click());
	await flush();
	expect(h.scan).not.toBeNull();
	// The scanner reports two codes before it closes.
	await act(async () => {
		const controls = { stop: () => undefined };
		h.scan?.({ getText: () => offer("desk-2") }, undefined, controls);
		h.scan?.({ getText: () => offer("desk-3") }, undefined, controls);
	});
	await flush();
	expect(h.bridgeConnect).toHaveBeenCalledTimes(2);
	expect(expectComputer.mock.calls.map(([id]) => id)).toEqual([
		"desk-2",
		"desk-3",
	]);
	expect(scanButton().disabled).toBe(true);
	return { b, c };
}

function expectStillConnecting() {
	const button = scanButton();
	expect(button.disabled).toBe(true);
	expect(button.textContent).toContain("connect.connecting");
}

beforeEach(() => {
	h.bridgeConnect.mockReset();
	h.toastDismiss.mockReset();
	h.scan = null;
	newest = 0;
	requests = [];
	for (const fn of [expectComputer, onStatus, onDone, onFailed]) fn.mockClear();
	container = document.createElement("div");
	document.body.append(container);
	root = createRoot(container);
});

afterEach(async () => {
	await act(async () => root.unmount());
	container.remove();
});

describe("MobilePairing superseded request", () => {
	it("ignores the older request succeeding after the newer one was sent", async () => {
		const { b, c } = await sendTwoRequests();
		const [reqB, reqC] = requests;

		await act(async () =>
			b.resolve({ connected: false, paired: false, serverId: "desk-2" }),
		);
		await flush();
		expect(onStatus).not.toHaveBeenCalled();
		expect(onDone).not.toHaveBeenCalled();
		expect(h.toastDismiss).not.toHaveBeenCalled();
		expect(reqB?.done).toHaveBeenCalledOnce();
		expectStillConnecting();

		const nextC = { connected: false, paired: false, serverId: "desk-3" };
		await act(async () => c.resolve(nextC));
		await flush();
		expect(onStatus).toHaveBeenCalledOnce();
		expect(onStatus).toHaveBeenCalledWith(nextC, reqC);
		expect(onDone).toHaveBeenCalledOnce();
		expect(reqC?.done).toHaveBeenCalledOnce();
		expect(scanButton().disabled).toBe(false);
	});

	it("ignores the older request failing after the newer one was sent", async () => {
		const { b, c } = await sendTwoRequests();
		const [reqB] = requests;

		await act(async () => b.reject(new Error("desk-2 refused the offer")));
		await flush();
		expect(onFailed).not.toHaveBeenCalled();
		expect(h.toastDismiss).not.toHaveBeenCalled();
		expect(reqB?.undo).not.toHaveBeenCalled();
		expect(reqB?.done).toHaveBeenCalledOnce();
		expect(container.textContent).not.toContain("desk-2 refused the offer");
		expectStillConnecting();

		await act(async () =>
			c.resolve({ connected: false, paired: false, serverId: "desk-3" }),
		);
		await flush();
		expect(onDone).toHaveBeenCalledOnce();
		expect(onFailed).not.toHaveBeenCalled();
		expect(scanButton().disabled).toBe(false);
	});

	it("still reports the newer request failing", async () => {
		const { b, c } = await sendTwoRequests();
		await act(async () =>
			b.resolve({ connected: false, paired: false, serverId: "desk-2" }),
		);
		await act(async () => c.reject(new Error("desk-3 refused the offer")));
		await flush();
		expect(onFailed).toHaveBeenCalledOnce();
		expect(h.toastDismiss).toHaveBeenCalledWith("bridge-progress");
		expect(requests[1]?.undo).toHaveBeenCalledOnce();
		expect(onDone).not.toHaveBeenCalled();
		expect(scanButton().disabled).toBe(false);
	});
});
