/**
 * Options for the Settings → Translate "Default service" list.
 *
 * Every engine is listed. A commercial engine that is missing its API key
 * (Azure also its region, OpenAI-compatible also its model) is marked
 * `needsConfig`, with `needsLabelKey` naming what is missing; the pane greys it
 * out and opens its card instead of making it the default. The current
 * selection is never marked, so a saved choice stays a normal item.
 */
import { isCommercialProviderConfigured } from "@/lib/translate/probe";
import {
	isCommercialTranslateProvider,
	TRANSLATE_SERVICES,
} from "@/lib/translate/services";
import type {
	CommercialTranslateProviderId,
	TranslateProviderConfig,
	TranslateProviderId,
	TranslateService,
} from "@/lib/translate/types";

export type NeedsConfigLabelKey =
	| "translate.provider.needsKey"
	| "translate.provider.needsKeyAndRegion"
	| "translate.provider.needsKeyAndModel";

export type DefaultServiceOption = {
	service: TranslateService;
	needsConfig: boolean;
	/** Set only when `needsConfig`. */
	needsLabelKey: NeedsConfigLabelKey | null;
};

export function needsConfigLabelKey(
	id: CommercialTranslateProviderId,
): NeedsConfigLabelKey {
	if (id === "azure") return "translate.provider.needsKeyAndRegion";
	if (id === "openaiCompatible") return "translate.provider.needsKeyAndModel";
	return "translate.provider.needsKey";
}

export function listDefaultServiceOptions(
	selected: TranslateProviderId,
	getConfig: (
		id: CommercialTranslateProviderId,
	) => TranslateProviderConfig | undefined,
	{
		agent = true,
	}: {
		/**
		 * Whether this device runs a local Agent. The tablet does not, so the
		 * Agent engine is left out unless it is already the saved choice.
		 */
		agent?: boolean;
	} = {},
): DefaultServiceOption[] {
	return TRANSLATE_SERVICES.filter(
		(service) => agent || service.id !== "agent" || service.id === selected,
	).map((service) => {
		const id = service.id;
		const needsConfig =
			isCommercialTranslateProvider(id) &&
			id !== selected &&
			!isCommercialProviderConfigured(id, getConfig(id));
		return {
			service,
			needsConfig,
			needsLabelKey:
				needsConfig && isCommercialTranslateProvider(id)
					? needsConfigLabelKey(id)
					: null,
		};
	});
}

/** Note shown under the default-service row for the fork's free web engines. */
export function defaultServiceNoteKey(
	id: TranslateProviderId,
): "translate.provider.googleNote" | "translate.provider.bingNote" | null {
	if (id === "bing") return "translate.provider.bingNote";
	if (id === "google" || id === "googleapi")
		return "translate.provider.googleNote";
	return null;
}
