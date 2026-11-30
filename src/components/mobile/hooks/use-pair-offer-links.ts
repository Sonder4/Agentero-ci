import { getCurrent, onOpenUrl } from "@tauri-apps/plugin-deep-link";
import { useEffect, useRef } from "react";
import { isTauri } from "@/lib/core/tauri";

export function isPairOfferUrl(value: string): boolean {
	try {
		const url = new URL(value);
		return (
			url.protocol === "agentero:" &&
			url.hostname === "pair" &&
			url.hash.startsWith("#offer=")
		);
	} catch {
		return false;
	}
}

/** The computer a pairing link points at (`serverId` in its offer), if any. */
export function pairOfferServerId(value: string): string | null {
	if (!isPairOfferUrl(value)) return null;
	try {
		const encoded = new URL(value).hash.slice("#offer=".length);
		const base64 = encoded.replace(/-/g, "+").replace(/_/g, "/");
		const json = atob(base64.padEnd(Math.ceil(base64.length / 4) * 4, "="));
		const offer = JSON.parse(json) as { serverId?: unknown };
		return typeof offer.serverId === "string" && offer.serverId
			? offer.serverId
			: null;
	} catch {
		return null;
	}
}

/** A link opened again within this window is the same delivery repeated. */
export const PAIR_OFFER_REPEAT_MS = 2000;

// Launch links already replayed by `getCurrent()`. Android returns the URL
// that started the app on every mount; accepting it again reopened a pairing
// dialog the user had just closed. Links opened while running are not kept
// here: the user may open the same link again on purpose.
const replayedLaunchOffers = new Set<string>();
let lastOpened: { value: string; at: number } | null = null;

/** Test hook: forget which links were already delivered. */
export function resetDeliveredPairOffers(): void {
	replayedLaunchOffers.clear();
	lastOpened = null;
}

/**
 * Accepts `agentero://pair#offer=…` deep links, both for the URL that launched
 * the app (once per app session) and for links opened while it is running
 * (every time, except an identical repeat within {@link PAIR_OFFER_REPEAT_MS}).
 */
export function usePairOfferLinks(onOffer: (offerUrl: string) => void) {
	const onOfferRef = useRef(onOffer);
	onOfferRef.current = onOffer;

	useEffect(() => {
		if (!isTauri()) return;
		let active = true;
		const acceptLaunch = (value: string) => {
			if (!active || !isPairOfferUrl(value) || replayedLaunchOffers.has(value))
				return;
			replayedLaunchOffers.add(value);
			onOfferRef.current(value);
		};
		const acceptOpened = (value: string) => {
			if (!active || !isPairOfferUrl(value)) return;
			const now = Date.now();
			if (
				lastOpened?.value === value &&
				now - lastOpened.at < PAIR_OFFER_REPEAT_MS
			)
				return;
			lastOpened = { value, at: now };
			// A link opened at runtime may also be what the next mount replays.
			replayedLaunchOffers.add(value);
			onOfferRef.current(value);
		};
		void getCurrent()
			.then((urls) => urls?.forEach(acceptLaunch))
			.catch(() => undefined);
		let unlisten: (() => void) | undefined;
		void onOpenUrl((urls) => urls.forEach(acceptOpened))
			.then((off) => {
				if (active) unlisten = off;
				else off();
			})
			.catch(() => undefined);
		return () => {
			active = false;
			unlisten?.();
		};
	}, []);
}
