// @vitest-environment happy-dom
// MobilePairing wired to the real useBridgeStatus. An unpair while a request
// is on its way retires that request: its late result must not leave the
// pairing screen. And a request that failed still ends, so the foreground
// check resumes the stored pairing afterwards.
import { act, createElement, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const h = vi.hoisted(() => ({
	bridgeConnect: vi.fn(),
	resume: vi.fn(),
	snapshot: vi.fn(),
}));

vi.mock("@zxing/browser", () => ({ BrowserQRCodeReader: class {} }));
vi.mock("sonner", () => ({
	toast: Object.assign(vi.fn(), {
		info: vi.fn(),
		loading: vi.fn(),
		success: vi.fn(),
		dismiss: vi.fn(),
	}),
}));
vi.mock("@/lib/core/tauri", async (original) => ({
	...(await original<typeof import("@/lib/core/tauri")>()),
	isTauri: () => true,
}));
vi.mock("@/lib/bridge/client", () => ({
	bridgeConnect: h.bridgeConnect,
	bridgeResume: h.resume,
	bridgeStatus: h.snapshot,
	listenBridgeProgress: async () => () => undefined,
	listenBridgeStatus: async () => () => undefined,
	listenPairPending: async () => () => undefined,
}));
vi.mock("@/lib/bridge/path", () => ({
	listenBridgePath: async () => () => undefined,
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

import { useBridgeStatus } from "@/components/mobile/hooks/use-bridge-status";
import { MobilePairing } from "@/components/mobile/mobile-pairing";

globalThis.IS_REACT_ACT_ENVIRONMENT = true;

const OFFER = `agentero://pair#offer=${btoa(JSON.stringify({ v: 1, serverId: "desk-2" })).replace(/=+$/, "")}`;
// Paired with desk-1, not connected: what launch and the foreground see.
const STORED = { connected: false, paired: true, serverId: "desk-1" };

let latest: ReturnType<typeof useBridgeStatus>;
let container: HTMLDivElement;
let root: Root;
const onDone = vi.fn();
const onFailed = vi.fn();

function Host() {
	const bridge = useBridgeStatus();
	latest = bridge;
	return createElement(MobilePairing, {
		presentation: "tablet",
		status: bridge.status,
		pending: bridge.pairPending,
		errorSeq: bridge.errorSeq,
		initialOffer: OFFER,
		onStatus: bridge.setStatus,
		onExpectComputer: bridge.expectComputer,
		onRefreshStatus: () => void bridge.refreshStatus(),
		onDone,
		onFailed,
	});
}

async function flush() {
	await act(async () => {
		for (let i = 0; i < 5; i++) await Promise.resolve();
	});
}

function deferred<T>() {
	let resolve!: (value: T) => void;
	const promise = new Promise<T>((res) => {
		resolve = res;
	});
	return { promise, resolve };
}

function scanButton() {
	const button = container.querySelector<HTMLButtonElement>(
		'[data-ui-action="bridge.pair.scan"]',
	);
	expect(button).not.toBeNull();
	return button as HTMLButtonElement;
}

async function mountAndConnect() {
	await act(async () => root.render(createElement(Host)));
	await flush();
	// The launch resume ran; only what follows counts.
	h.resume.mockClear();
	h.snapshot.mockClear();
	const connect = [...container.querySelectorAll("button")].find((b) =>
		b.textContent?.includes("connect.action"),
	);
	expect(connect).toBeDefined();
	await act(async () => connect?.click());
}

async function returnToForeground() {
	Object.defineProperty(document, "visibilityState", {
		configurable: true,
		get: () => "visible",
	});
	await act(async () => document.dispatchEvent(new Event("visibilitychange")));
	await flush();
}

beforeEach(() => {
	h.bridgeConnect.mockReset();
	h.resume.mockReset().mockResolvedValue(STORED);
	h.snapshot.mockReset().mockResolvedValue(STORED);
	onDone.mockClear();
	onFailed.mockClear();
	container = document.createElement("div");
	document.body.append(container);
	root = createRoot(container);
});

afterEach(async () => {
	await act(async () => root.unmount());
	container.remove();
});

describe("MobilePairing with the bridge status hook", () => {
	it("ignores a request's result once the pairing was removed meanwhile", async () => {
		const call = deferred<unknown>();
		h.bridgeConnect.mockReturnValueOnce(call.promise);
		await mountAndConnect();
		expect(h.bridgeConnect).toHaveBeenCalledOnce();

		// The sidebar unpairs while bridgeConnect is on its way.
		await act(async () =>
			latest.setStatus({ connected: false, paired: false }),
		);
		await act(async () =>
			call.resolve({ connected: true, paired: true, serverId: "desk-2" }),
		);
		await flush();

		expect(onDone).not.toHaveBeenCalled();
		expect(latest.status.connected).toBe(false);
		expect(latest.status.paired).toBe(false);
		// The screen's own attempt ended: the spinner stopped.
		expect(scanButton().disabled).toBe(false);
	});

	it("resumes from the foreground after the newest request failed", async () => {
		h.bridgeConnect.mockRejectedValueOnce(new Error("bad offer"));
		await mountAndConnect();
		await flush();
		expect(onFailed).toHaveBeenCalledOnce();
		expect(scanButton().disabled).toBe(false);
		// The failure read the native status back once.
		expect(h.snapshot).toHaveBeenCalledOnce();
		h.snapshot.mockClear();

		await returnToForeground();
		expect(h.snapshot).toHaveBeenCalledOnce();
		expect(h.resume).toHaveBeenCalledOnce();
	});

	it("shows the restored computer after a connect that failed late", async () => {
		// Saving the new pairing failed after the old link stopped: the
		// native side restarted desk-1 and reports it through bridgeStatus.
		h.bridgeConnect.mockRejectedValueOnce(new Error("disk full"));
		h.snapshot.mockResolvedValue({
			connected: true,
			paired: true,
			serverId: "desk-1",
		});
		await mountAndConnect();
		await flush();

		expect(onFailed).toHaveBeenCalledOnce();
		expect(h.snapshot).toHaveBeenCalledOnce();
		expect(latest.status).toMatchObject({
			connected: true,
			paired: true,
			serverId: "desk-1",
		});
		expect(onDone).not.toHaveBeenCalled();
	});
});
