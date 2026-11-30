// @vitest-environment happy-dom
// The pairing progress toast: it must not spin forever, whether the link
// ends on `connected` followed by a phase it does not know, or on an error with no
// closing phase at all.
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const h = vi.hoisted(() => ({
	progress: null as ((phase: string) => void) | null,
	toast: {
		loading: vi.fn(),
		success: vi.fn(),
		info: vi.fn(),
		dismiss: vi.fn(),
	},
}));

vi.mock("@zxing/browser", () => ({ BrowserQRCodeReader: class {} }));
vi.mock("sonner", () => ({ toast: Object.assign(vi.fn(), h.toast) }));
vi.mock("@/lib/bridge/client", async (original) => ({
	...(await original<typeof import("@/lib/bridge/client")>()),
	listenBridgeProgress: async (handler: (phase: string) => void) => {
		h.progress = handler;
		return () => {
			h.progress = null;
		};
	},
}));
vi.mock("react-i18next", async (original) => ({
	...(await original<typeof import("react-i18next")>()),
	useTranslation: () => ({ t: (key: string) => key }),
}));

import { useBridgeProgressToast } from "@/components/mobile/mobile-pairing";

globalThis.IS_REACT_ACT_ENVIRONMENT = true;

function Probe({ lastError, seq }: { lastError?: string; seq?: number }) {
	useBridgeProgressToast(lastError, seq);
	return null;
}

let container: HTMLDivElement;
let root: Root;

async function render(lastError?: string, seq = 0) {
	await act(async () => {
		root.render(createElement(Probe, { lastError, seq }));
	});
	await act(async () => {
		await Promise.resolve();
	});
}

async function emit(phase: string) {
	await act(async () => h.progress?.(phase));
}

beforeEach(() => {
	container = document.createElement("div");
	document.body.append(container);
	root = createRoot(container);
	for (const fn of Object.values(h.toast)) fn.mockClear();
});

afterEach(async () => {
	await act(async () => root.unmount());
	container.remove();
});

describe("useBridgeProgressToast", () => {
	it("ends on success after connected, ignores a later unknown phase and keeps it on unmount", async () => {
		await render();
		await emit("pairing");
		await emit("connected");
		await emit("somethingNew");

		expect(h.toast.loading).toHaveBeenCalledTimes(1);
		expect(h.toast.success).toHaveBeenCalledTimes(1);
		await act(async () => root.unmount());
		expect(h.toast.dismiss).not.toHaveBeenCalled();
		root = createRoot(container);
	});

	it("drops the spinner when the bridge reports an error", async () => {
		await render();
		await emit("pairing");
		expect(h.toast.loading).toHaveBeenCalledTimes(1);

		await render("Pairing was not approved");
		expect(h.toast.dismiss).toHaveBeenCalledWith("bridge-progress");
	});

	it("drops the spinner again when the same error repeats on a retry", async () => {
		const denied = "Pairing was not approved";
		await render();
		await emit("pairing");
		await render(denied, 1);
		expect(h.toast.dismiss).toHaveBeenCalledTimes(1);

		// Retry: a new spinner, then the identical error text once more.
		await emit("pairing");
		expect(h.toast.loading).toHaveBeenCalledTimes(2);
		await render(denied, 2);
		expect(h.toast.dismiss).toHaveBeenCalledTimes(2);
	});

	it("dismisses a spinner left on unmount", async () => {
		await render();
		await emit("relayConnecting");
		await act(async () => root.unmount());
		expect(h.toast.dismiss).toHaveBeenCalledWith("bridge-progress");
		root = createRoot(container);
	});
});
