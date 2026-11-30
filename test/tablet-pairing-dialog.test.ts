// @vitest-environment happy-dom
// The tablet pairing dialog: it must finish once the computer approves (on the
// relay alone or after a direct path), and a dialog the user closed must stay
// closed even while the request is still waiting.
import { act, createElement, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { StoreApi } from "zustand";

type Status = {
	connected: boolean;
	paired: boolean;
	serverId?: string;
	path?: string;
};
type Pending = { requestId: string; verificationCode: string } | null;
type BridgeSlice = { status: Status; pairPending: Pending; errorSeq: number };

const h = vi.hoisted(() => ({
	bridge: null as unknown as StoreApi<BridgeSlice>,
	bridgeStatus: vi.fn(),
	identifyBridgeVault: vi.fn(),
	activateVault: vi.fn(),
	refreshAll: vi.fn(),
	getTabs: vi.fn(),
	applyDiskChange: vi.fn(),
	notifyWarning: vi.fn(),
	notifyInfo: vi.fn(),
	vaultPath: null as string | null,
	launchUrls: [] as string[],
	openUrl: null as ((urls: string[]) => void) | null,
	pairingProps: null as null | {
		onDone: () => void;
		onAttempt?: () => void;
		onFailed?: () => void;
	},
	t: (key: string) => key,
}));

vi.mock("@/lib/core/tauri", async (original) => ({
	...(await original<typeof import("@/lib/core/tauri")>()),
	isTauri: () => true,
}));
vi.mock("@tauri-apps/plugin-deep-link", () => ({
	getCurrent: async () => [...h.launchUrls],
	onOpenUrl: async (handler: (urls: string[]) => void) => {
		h.openUrl = handler;
		return () => {
			h.openUrl = null;
		};
	},
}));
vi.mock("@/components/mobile/hooks/use-bridge-status", async () => {
	const { createStore, useStore } = await import("zustand");
	h.bridge = createStore<BridgeSlice>(() => ({
		status: { connected: false, paired: false },
		pairPending: null,
		errorSeq: 0,
	}));
	return {
		useBridgeStatus() {
			const status = useStore(h.bridge, (s) => s.status);
			const pairPending = useStore(h.bridge, (s) => s.pairPending);
			const errorSeq = useStore(h.bridge, (s) => s.errorSeq);
			return {
				status,
				pairPending,
				errorSeq,
				setStatus: (next: Status) => h.bridge.setState({ status: next }),
				clearPairPending: () => h.bridge.setState({ pairPending: null }),
				expectComputer: () => () => undefined,
			};
		},
	};
});
vi.mock("@/components/mobile/mobile-pairing", () => ({
	MobilePairing(props: {
		onDone: () => void;
		onAttempt?: () => void;
		onFailed?: () => void;
	}) {
		h.pairingProps = props;
		return null;
	},
}));
// A plain dialog: renders while open and exposes the close path that the X
// button, outside taps and the Android back key all go through.
vi.mock("@/components/ui/dialog", async () => {
	const { createElement: el } = await import("react");
	return {
		Dialog({
			open,
			onOpenChange,
			children,
		}: {
			open: boolean;
			onOpenChange: (open: boolean) => void;
			children: ReactNode;
		}) {
			if (!open) return null;
			return el(
				"div",
				{ "data-testid": "dialog" },
				el("button", {
					type: "button",
					"data-testid": "close",
					onClick: () => onOpenChange(false),
				}),
				children,
			);
		},
		DialogContent: ({ children }: { children: ReactNode }) =>
			el("div", null, children),
		DialogTitle: ({ children }: { children: ReactNode }) =>
			el("h2", null, children),
	};
});
vi.mock("@/lib/bridge/client", () => ({ bridgeStatus: h.bridgeStatus }));
vi.mock("@/lib/bridge/vault-scope", () => ({
	OPEN_BRIDGE_VAULT_EVENT: "agentero:open-bridge-vault",
	identifyBridgeVault: h.identifyBridgeVault,
	isBridgeVaultPath: (p: unknown) =>
		typeof p === "string" && p.startsWith("remote:bridge-"),
}));
vi.mock("@/lib/vault/actions", () => ({
	activateVault: h.activateVault,
	refreshAll: h.refreshAll,
}));
vi.mock("@/lib/vault/session", () => ({
	getSavedTabletBridgeVault: () => null,
}));
vi.mock("@/lib/vault/store", () => ({ getVaultPath: () => h.vaultPath }));
vi.mock("@/lib/workspace/store", () => ({ getTabs: h.getTabs }));
vi.mock("@/lib/workspace/persistence", () => ({
	applyDiskChange: h.applyDiskChange,
}));
vi.mock("@/lib/core/notify", () => ({
	notifyError: vi.fn(),
	notifyWarning: h.notifyWarning,
	notifyInfo: h.notifyInfo,
}));
vi.mock("react-i18next", async (original) => ({
	...(await original<typeof import("react-i18next")>()),
	useTranslation: () => ({ t: h.t }),
}));

import { resetDeliveredPairOffers } from "@/components/mobile/hooks/use-pair-offer-links";
import { TabletVaultConnection } from "@/components/shell/tablet-vault-connection";

globalThis.IS_REACT_ACT_ENVIRONMENT = true;

const OFFER = `agentero://pair#offer=${btoa(JSON.stringify({ serverId: "desk-1" }))}`;
const VAULT = { handle: "remote:bridge-desk-1", serverId: "desk-1" };
const PENDING = { requestId: "pair_1", verificationCode: "509-656" };

let container: HTMLDivElement;
let root: Root | null = null;

async function flush() {
	await act(async () => {
		for (let i = 0; i < 5; i++) await Promise.resolve();
	});
}

async function mount() {
	root = createRoot(container);
	await act(async () => {
		root?.render(createElement(TabletVaultConnection));
	});
	await flush();
}

async function unmount() {
	await act(async () => root?.unmount());
	root = null;
}

function dialogOpen() {
	return container.querySelector('[data-testid="dialog"]') !== null;
}

async function setBridge(patch: Partial<BridgeSlice>) {
	if (patch.status) h.bridgeStatus.mockResolvedValue(patch.status);
	await act(async () => h.bridge.setState(patch));
	await flush();
}

async function closeDialog() {
	const close = container.querySelector<HTMLButtonElement>(
		'[data-testid="close"]',
	);
	await act(async () => close?.click());
	await flush();
}

beforeEach(async () => {
	container = document.createElement("div");
	document.body.append(container);
	resetDeliveredPairOffers();
	h.launchUrls = [OFFER];
	h.vaultPath = null;
	h.pairingProps = null;
	h.bridgeStatus.mockReset().mockResolvedValue({
		connected: false,
		paired: false,
	});
	h.identifyBridgeVault.mockReset().mockResolvedValue(VAULT);
	h.activateVault.mockReset().mockResolvedValue(undefined);
	h.refreshAll.mockReset();
	h.getTabs.mockReset().mockReturnValue([]);
	h.applyDiskChange.mockReset().mockResolvedValue(undefined);
	h.notifyWarning.mockReset();
	h.notifyInfo.mockReset();
	h.bridge?.setState({
		status: { connected: false, paired: false },
		pairPending: null,
		errorSeq: 0,
	});
});

afterEach(async () => {
	await unmount();
	container.remove();
});

describe("tablet pairing dialog finishes on approval", () => {
	it("rechecks open text files and notes in the same Vault after reconnecting", async () => {
		h.launchUrls = [];
		h.vaultPath = VAULT.handle;
		h.identifyBridgeVault.mockResolvedValueOnce(null);
		const note = `${VAULT.handle}/paper/NOTES.md`;
		const draft = `${VAULT.handle}/writing/draft.tex`;
		h.getTabs.mockReturnValue([
			{ mode: "paper", path: `${VAULT.handle}/paper`, notesPath: note },
			{ mode: "markdown", path: note },
			{ mode: "text", path: draft },
			{ mode: "markdown", path: "remote:bridge-desk-2/other.md" },
		]);
		await mount();
		await setBridge({
			status: { connected: true, paired: true, serverId: "desk-1" },
		});
		expect(h.refreshAll).toHaveBeenCalledOnce();
		expect(h.applyDiskChange.mock.calls).toEqual([[note], [draft]]);
		expect(h.activateVault).not.toHaveBeenCalled();
	});

	it("closes and opens the Vault when approval arrives on the relay only", async () => {
		await mount();
		expect(dialogOpen()).toBe(true);
		await setBridge({ pairPending: PENDING });

		await setBridge({
			status: { connected: true, paired: true, serverId: "desk-1" },
		});

		expect(dialogOpen()).toBe(false);
		expect(h.activateVault).toHaveBeenCalledWith(VAULT.handle);
	});

	it("closes after the direct path is attached", async () => {
		await mount();
		await setBridge({ pairPending: PENDING });

		await setBridge({
			status: {
				connected: true,
				paired: true,
				serverId: "desk-1",
				path: "Ipv4LanDirect",
			},
		});

		expect(dialogOpen()).toBe(false);
		expect(h.activateVault).toHaveBeenCalledTimes(1);
	});

	it("closes even if the computer has no Vault to identify yet", async () => {
		h.identifyBridgeVault.mockResolvedValue(null);
		await mount();
		await setBridge({
			status: { connected: true, paired: true, serverId: "desk-1" },
		});
		expect(dialogOpen()).toBe(false);
		expect(h.activateVault).not.toHaveBeenCalled();
		// Says why nothing opened instead of returning silently. Right after
		// pairing it replaces the "connected" toast as information, so it does
		// not read like a failed connection.
		expect(h.notifyInfo).toHaveBeenCalledWith("connect.connectedNoVault", {
			id: "bridge-progress",
		});
		expect(h.notifyWarning).not.toHaveBeenCalled();
	});

	it("warns when the user asks for the computer's Vault and none is open", async () => {
		h.identifyBridgeVault.mockResolvedValue(null);
		h.bridgeStatus.mockResolvedValue({
			connected: true,
			paired: true,
			serverId: "desk-1",
		});
		await mount();
		await act(async () => {
			window.dispatchEvent(new Event("agentero:open-bridge-vault"));
		});
		await flush();
		expect(h.notifyWarning).toHaveBeenCalledWith(
			"connect.noVault",
			expect.anything(),
		);
		expect(h.notifyInfo).not.toHaveBeenCalled();
	});

	it("stays open while bridgeConnect has returned but approval is pending", async () => {
		await mount();
		await setBridge({ pairPending: PENDING });
		await act(async () => h.pairingProps?.onDone());
		await flush();
		expect(dialogOpen()).toBe(true);
	});
});

describe("closing the pairing dialog by hand", () => {
	it("does not bounce back on status updates, onDone or the replayed launch link", async () => {
		await mount();
		await setBridge({ pairPending: PENDING });

		await closeDialog();
		expect(dialogOpen()).toBe(false);

		// Status churn while the request is still waiting.
		await setBridge({
			status: { connected: false, paired: false, serverId: "desk-1" },
		});
		// The in-flight bridgeConnect resolving after the close.
		await act(async () => h.pairingProps?.onDone());
		await flush();
		// Android replaying the launch link from getCurrent() on remount.
		await unmount();
		await mount();

		expect(dialogOpen()).toBe(false);
	});

	it("opens again when the user opens the same link again at runtime", async () => {
		h.launchUrls = [];
		await mount();
		h.openUrl?.([OFFER]);
		await flush();
		expect(dialogOpen()).toBe(true);
		await closeDialog();

		vi.useFakeTimers({ toFake: ["Date"] });
		try {
			// An identical repeat right away is one delivery, not a new open.
			h.openUrl?.([OFFER]);
			await flush();
			expect(dialogOpen()).toBe(false);

			vi.setSystemTime(Date.now() + 2500);
			h.openUrl?.([OFFER]);
			await flush();
			expect(dialogOpen()).toBe(true);
		} finally {
			vi.useRealTimers();
		}
	});

	it("opens the Vault on approval even if closed before the code arrived", async () => {
		await mount();
		// The request is sent, but PairPending has not come back yet.
		await act(async () => h.pairingProps?.onAttempt?.());
		await setBridge({
			status: { connected: false, paired: false, serverId: "desk-1" },
		});
		await closeDialog();

		await setBridge({
			status: { connected: true, paired: true, serverId: "desk-1" },
		});

		expect(dialogOpen()).toBe(false);
		expect(h.activateVault).toHaveBeenCalledWith(VAULT.handle);
	});

	it("keeps the request in the background and opens the Vault once approved", async () => {
		await mount();
		await setBridge({ pairPending: PENDING });
		await closeDialog();

		await setBridge({
			status: { connected: true, paired: true, serverId: "desk-1" },
		});

		expect(dialogOpen()).toBe(false);
		expect(h.activateVault).toHaveBeenCalledWith(VAULT.handle);
	});

	it("still reopens when the user asks to connect again", async () => {
		await mount();
		await closeDialog();
		await act(async () => {
			window.dispatchEvent(new Event("agentero:open-bridge-vault"));
		});
		await flush();
		expect(dialogOpen()).toBe(true);
	});

	it("accepts a different pairing link after closing", async () => {
		await mount();
		await closeDialog();
		const other = `agentero://pair#offer=${btoa(JSON.stringify({ serverId: "desk-2" }))}`;
		h.openUrl?.([other]);
		await flush();
		expect(dialogOpen()).toBe(true);
	});
});

describe("a failed pairing request is forgotten", () => {
	const resumeOldPairing = () =>
		setBridge({
			status: { connected: true, paired: true, serverId: "desk-old" },
		});

	it("does not treat a later resume as approval after the request failed", async () => {
		await mount();
		await act(async () => h.pairingProps?.onAttempt?.());
		// The computer denied it: the bridge reports an error event.
		await setBridge({
			status: { connected: false, paired: true, serverId: "desk-1" },
			errorSeq: 1,
		});
		await closeDialog();

		await resumeOldPairing();
		expect(h.activateVault).not.toHaveBeenCalled();
	});

	it("does not treat a later resume as approval after sending failed", async () => {
		await mount();
		await act(async () => h.pairingProps?.onAttempt?.());
		await act(async () => h.pairingProps?.onFailed?.());
		await closeDialog();

		await resumeOldPairing();
		expect(h.activateVault).not.toHaveBeenCalled();
	});
});
