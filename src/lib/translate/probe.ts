/**
 * Availability probes for free MT and commercial BYOK providers (excludes Agent).
 * Used by Settings → Translate when the default-service Select opens or on Confirm.
 */

import { errorText } from "@/lib/core/error";
import { hasSecret, isSecretMask } from "@/lib/core/secret-mask";
import { isTauri } from "@/lib/core/tauri";
import { invokeTranslateText } from "@/lib/translate/api";
import type {
	CommercialTranslateProviderId,
	FreeTranslateProviderId,
	TranslateProviderConfig,
} from "@/lib/translate/types";
import { FREE_MT_PROVIDER_IDS } from "@/lib/translate/types";
import type { ProbeStatus } from "@/lib/ui/probe-status";

/** Short probe sample: en → zh-CN, minimal payload. */
const PROBE_TEXT = "Hi";
const PROBE_SOURCE = "en";
const PROBE_TARGET = "zh-CN";

/** Host timeout for each probe request (ms). */
export const TRANSLATE_PROBE_TIMEOUT_MS = 5_000;

export type FreeMtProbeStatus = ProbeStatus;

export type FreeMtProbeMap = Partial<
	Record<FreeTranslateProviderId, FreeMtProbeStatus>
>;

export type CommercialMtProbeMap = Partial<
	Record<CommercialTranslateProviderId, FreeMtProbeStatus>
>;

export type ProbeFreeMtOptions = {
	/** Per-request timeout; default {@link TRANSLATE_PROBE_TIMEOUT_MS}. */
	timeoutMs?: number;
	/** Called as each provider finishes (progressive UI). */
	onResult?: (id: FreeTranslateProviderId, ok: boolean) => void;
	/**
	 * Optional abort: when aborted, remaining probes still resolve as fail
	 * (Tauri invoke cannot cancel in-flight host work).
	 */
	signal?: AbortSignal;
};

export type ProbeCommercialMtOptions = {
	config: TranslateProviderConfig;
	/** Per-request timeout; default {@link TRANSLATE_PROBE_TIMEOUT_MS}. */
	timeoutMs?: number;
	signal?: AbortSignal;
};

export function isCommercialProviderConfigured(
	id: CommercialTranslateProviderId,
	config: TranslateProviderConfig | undefined,
): boolean {
	if (!hasSecret(config?.apiKey)) return false;
	if (id === "azure" && !config?.region.trim()) return false;
	if (id === "openaiCompatible" && !config?.model.trim()) return false;
	return true;
}

async function probeOne(
	id: FreeTranslateProviderId,
	opts: ProbeFreeMtOptions,
): Promise<boolean> {
	if (opts.signal?.aborted) return false;
	if (!isTauri()) return false;
	try {
		const text = await invokeTranslateText({
			text: PROBE_TEXT,
			sourceLang: PROBE_SOURCE,
			targetLang: PROBE_TARGET,
			provider: id,
			timeoutMs: opts.timeoutMs ?? TRANSLATE_PROBE_TIMEOUT_MS,
		});
		return text.trim().length > 0;
	} catch {
		return false;
	}
}

/**
 * Probe free MT engines in parallel. Hosted Agentero only checks sign-in:
 * opening a provider picker must never create a billable translation.
 * Results stream via `onResult`; returned map is the final snapshot.
 */
export async function probeFreeMtProviders(
	opts: ProbeFreeMtOptions = {},
): Promise<Record<FreeTranslateProviderId, boolean>> {
	const results = await Promise.all(
		FREE_MT_PROVIDER_IDS.map(async (id) => {
			const ok = await probeOne(id, opts);
			opts.onResult?.(id, ok);
			return [id, ok] as const;
		}),
	);
	const map = {} as Record<FreeTranslateProviderId, boolean>;
	for (const [id, ok] of results) {
		map[id] = ok;
	}
	return map;
}

export type TranslateConnectionResult =
	| { ok: true }
	| { ok: false; error: string };

/**
 * Explicit "Test connection" for the default service: one request with the
 * fixed synthetic sample (never paper text). Unlike the probes it keeps the
 * Host error, so the user can see whether DNS, TLS, a timeout or the service
 * itself failed before switching engines.
 */
export async function testTranslateConnection(
	id: FreeTranslateProviderId | CommercialTranslateProviderId,
	config?: TranslateProviderConfig,
): Promise<TranslateConnectionResult> {
	if (!isTauri()) return { ok: false, error: "desktop only" };
	const rawKey = config?.apiKey.trim() ?? "";
	try {
		const text = await invokeTranslateText({
			text: PROBE_TEXT,
			sourceLang: PROBE_SOURCE,
			targetLang: PROBE_TARGET,
			provider: id,
			...(config
				? {
						// Mask → Host resolves the saved key; never echo it back.
						apiKey: rawKey && !isSecretMask(rawKey) ? rawKey : undefined,
						baseUrl: config.baseUrl,
						region: config.region,
						model: config.model,
						extraRequestBody: config.extraRequestBody,
					}
				: {}),
			timeoutMs: TRANSLATE_PROBE_TIMEOUT_MS,
		});
		return text.trim()
			? { ok: true }
			: { ok: false, error: "empty translation" };
	} catch (error) {
		return { ok: false, error: errorText(error) };
	}
}

export async function probeCommercialMtProvider(
	id: CommercialTranslateProviderId,
	opts: ProbeCommercialMtOptions,
): Promise<boolean> {
	if (opts.signal?.aborted) return false;
	if (!isCommercialProviderConfigured(id, opts.config)) return false;
	if (!isTauri()) return false;
	const rawKey = opts.config.apiKey.trim();
	try {
		const text = await invokeTranslateText({
			text: PROBE_TEXT,
			sourceLang: PROBE_SOURCE,
			targetLang: PROBE_TARGET,
			provider: id,
			// Mask → Host resolves from durable settings; real draft key is sent once.
			apiKey: rawKey && !isSecretMask(rawKey) ? rawKey : undefined,
			baseUrl: opts.config.baseUrl,
			region: opts.config.region,
			model: opts.config.model,
			extraRequestBody: opts.config.extraRequestBody,
			timeoutMs: opts.timeoutMs ?? TRANSLATE_PROBE_TIMEOUT_MS,
		});
		return text.trim().length > 0;
	} catch {
		return false;
	}
}
