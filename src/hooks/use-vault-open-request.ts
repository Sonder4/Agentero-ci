/**
 * Listen for Host vault open requests (CLI deep link / second instance).
 */

import { useEffect } from "react";
import { takePendingVaultOpen } from "@/lib/cli/api";
import { events } from "@/lib/core/bindings";
import { notifyError } from "@/lib/core/notify";
import { isTauri } from "@/lib/core/tauri";
import { listenEventSafe, toSafeDisposer } from "@/lib/core/tauri-events";
import { openLocalVaultPath } from "@/lib/vault/actions";

export function useVaultOpenRequest(): void {
	useEffect(() => {
		if (!isTauri()) return;
		let cancelled = false;
		let draining = false;
		let pending = false;

		const drain = async () => {
			if (cancelled) return;
			pending = true;
			if (draining) return;
			draining = true;
			try {
				while (pending && !cancelled) {
					pending = false;
					const path = await takePendingVaultOpen();
					if (path && !cancelled) await openLocalVaultPath(path);
				}
			} catch {
				// Startup with a Host that does not implement the command.
			} finally {
				draining = false;
			}
		};

		// The event only wakes the drain. The Host mailbox holds the newest
		// path even when wakeups are delivered out of order or coalesce.
		const openSubscription = events.vaultOpenRequest.listen(() => {
			void drain();
		});
		const offOpen = toSafeDisposer(openSubscription);
		const offError = listenEventSafe(events.vaultOpenError, (payload) => {
			if (payload?.message) notifyError(payload.message);
		});

		// Subscribe before taking a path queued during desktop startup.
		void openSubscription.then(drain).catch(() => undefined);

		return () => {
			cancelled = true;
			offOpen();
			offError();
		};
	}, []);
}
