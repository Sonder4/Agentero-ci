/**
 * Free MT engines this fork keeps after upstream removed them: Google gtx
 * (`googleapi` / `google`) and Bing web (`bing`). Host side:
 * `crates/agentero-core/src/features/translate/fork_engines.rs`.
 *
 * `types.ts` only spreads these into `FreeTranslateProviderId` and
 * `FREE_MT_PROVIDER_IDS`, so an upstream sync meets two lines there.
 * `test/translate-fork-providers.test.ts` fails if a merge drops them.
 */
export const FORK_FREE_MT_PROVIDER_IDS = [
	"googleapi",
	"google",
	"bing",
] as const;

export type ForkFreeTranslateProviderId =
	(typeof FORK_FREE_MT_PROVIDER_IDS)[number];
