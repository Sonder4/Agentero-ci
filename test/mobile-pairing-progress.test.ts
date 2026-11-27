import { describe, expect, it, vi } from "vitest";

vi.mock("@zxing/browser", () => ({ BrowserQRCodeReader: class {} }));
vi.mock("sonner", () => ({
	toast: Object.assign(vi.fn(), {
		loading: vi.fn(),
		success: vi.fn(),
		dismiss: vi.fn(),
	}),
}));

import { pairOfferServerId } from "@/components/mobile/hooks/use-pair-offer-links";
import {
	bridgeProgressToastKind,
	isPairingInFlight,
} from "@/components/mobile/mobile-pairing";

const offer = (serverId: string) =>
	`agentero://pair#offer=${btoa(JSON.stringify({ v: 1, serverId })).replace(/=+$/, "")}`;
const PENDING = { requestId: "pair_1", verificationCode: "509-656" };

describe("bridgeProgressToastKind", () => {
	it("treats steps before the desktop answers as loading", () => {
		for (const phase of [
			"relayConnecting",
			"e2eeHandshake",
			"pairing",
			"authenticating",
		]) {
			expect(bridgeProgressToastKind(phase)).toBe("loading");
		}
	});

	it("ends the spinner on connected and on an offline LAN link", () => {
		expect(bridgeProgressToastKind("connected")).toBe("success");
		expect(bridgeProgressToastKind("offlineLanConnected")).toBe("success");
	});

	it("ignores a phase it does not know", () => {
		expect(bridgeProgressToastKind("somethingNew")).toBe("ignore");
	});
});

describe("pairOfferServerId", () => {
	it("reads the computer id from a pairing link", () => {
		expect(pairOfferServerId(offer("desk-1"))).toBe("desk-1");
	});

	it("returns null for other links or a broken offer", () => {
		expect(pairOfferServerId("agentero://open#offer=abc")).toBeNull();
		expect(pairOfferServerId("agentero://pair#offer=%%%")).toBeNull();
	});
});

describe("isPairingInFlight", () => {
	const waiting = { connected: false, paired: false, serverId: "desk-1" };

	it("blocks a retry to the same computer while its request waits", () => {
		expect(isPairingInFlight(offer("desk-1"), waiting, PENDING)).toBe(true);
	});

	it("still counts a waiting request when an older pairing profile is stored", () => {
		// `paired` only says a profile is saved (another computer, or before a
		// revoke); the new request is still waiting.
		expect(
			isPairingInFlight(offer("desk-1"), { ...waiting, paired: true }, PENDING),
		).toBe(true);
	});

	it("allows a retry to another computer", () => {
		expect(isPairingInFlight(offer("desk-2"), waiting, PENDING)).toBe(false);
	});

	it("blocks a repeat after a failure once a new request waits", () => {
		// The native loop retries after a failure and keeps the old error text
		// while its new request (with a new code) waits: that text must not let
		// a second request through.
		expect(
			isPairingInFlight(
				offer("desk-1"),
				{ ...waiting, lastError: "Relay connection lost" },
				{ requestId: "pair_2", verificationCode: "771-204" },
			),
		).toBe(true);
	});

	it("allows a retry once the request failed, finished or was never sent", () => {
		// A failure clears the pending code (see useBridgeStatus), so a failed
		// request reaches here with no pending at all.
		expect(
			isPairingInFlight(
				offer("desk-1"),
				{ ...waiting, lastError: "Pairing was not approved" },
				null,
			),
		).toBe(false);
		expect(
			isPairingInFlight(
				offer("desk-1"),
				{ ...waiting, connected: true, paired: true },
				PENDING,
			),
		).toBe(false);
		expect(isPairingInFlight(offer("desk-1"), waiting, null)).toBe(false);
	});
});
