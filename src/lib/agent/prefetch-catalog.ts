/**
 * App-startup soft probe for catalog ACP agents.
 *
 * Runs independently of the Agent sidebar (which is lazy-mounted). Host emits
 * `agent:registry-changed` after each probe so a later-mounted panel refreshes.
 */
import { probeCatalogAgent, scanCatalog } from "@/lib/agent/api";
import { isTauri } from "@/lib/core/tauri";

let discovery: Promise<void> | undefined;

/**
 * Scan PATH/catalog once, then ACP-initialize agents that are installed but not
 * yet ready. Resolves after discovery so callers can read any newly registered
 * agents while the ACP probes continue in the background.
 */
export function prefetchAgentCatalog(): Promise<void> {
	if (!isTauri()) return Promise.resolve();
	discovery ??= scanCatalog()
		.then((scan) => {
			const candidates = scan.entries.filter(
				(e) =>
					e.acpCommandAvailable &&
					(e.acpStatus === "not-probed" || e.acpStatus === "failed"),
			);
			if (candidates.length === 0) return;
			void Promise.allSettled(
				candidates.map((entry) => probeCatalogAgent(entry.templateId)),
			);
		})
		.catch(() => {
			// Background warm-up; Settings / Doctor / panel scan remain authoritative.
		});
	return discovery;
}
