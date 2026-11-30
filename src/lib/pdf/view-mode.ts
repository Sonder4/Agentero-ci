/**
 * Per-paper PDF reading view, kept in localStorage so reopening a paper returns
 * to the mode the reader last used. The dual-pane mode is not stored: it is
 * derived from whether the paper's translation pane is open in the workspace,
 * so closing that tab always falls back to the last single-pane view.
 */

import { readJsonStorage, writeJsonStorage } from "@/lib/core/storage";
import { normalizePathKey } from "@/lib/vault/path";

/** `dual` is derived from the translation tab; only the other two persist. */
export type PdfViewMode = "original" | "translated" | "dual";

type StoredMode = Exclude<PdfViewMode, "dual">;

const KEY = "agentero-pdf-view-mode";
/**
 * Default view carried over from the removed global `translate.displayMode`
 * setting. It is a *standing* default: every paper with no per-paper record
 * opens on it, so upgrading does not silently change how the library reads.
 * A per-paper choice written later always wins; this is never cleared.
 */
const LEGACY_DEFAULT_KEY = "agentero-pdf-view-mode-legacy-default";

/** What the removed global setting mapped to, including 对照. */
export type LegacyViewDefault = PdfViewMode;

function readMap(): Record<string, StoredMode> {
	const parsed = readJsonStorage<unknown>(KEY, {});
	return parsed && typeof parsed === "object" && !Array.isArray(parsed)
		? (parsed as Record<string, StoredMode>)
		: {};
}

/**
 * Record the removed global display mode as the standing default view.
 * `overlay` was an in-place translation → 译文; `dualPane` was a side-by-side
 * pane → 对照. Idempotent: the first migration wins, so a later boot that still
 * carries the stale global value cannot rewrite a reader's newer default.
 */
export function adoptLegacyDisplayMode(
	displayMode: "overlay" | "dualPane" | null | undefined,
): void {
	if (displayMode !== "overlay" && displayMode !== "dualPane") return;
	if (readJsonStorage<unknown>(LEGACY_DEFAULT_KEY, null) !== null) return;
	writeJsonStorage(LEGACY_DEFAULT_KEY, displayMode);
}

/**
 * Standing default from the removed global setting, or null when the reader
 * never had one (fresh install) or it was not recognised.
 */
function legacyDefault(): LegacyViewDefault | null {
	const raw = readJsonStorage<unknown>(LEGACY_DEFAULT_KEY, null);
	if (raw === "overlay") return "translated";
	if (raw === "dualPane") return "dual";
	return null;
}

/**
 * Last single-pane view for this paper. Loose PDFs without a paper path are
 * not tracked and always open on the original.
 *
 * `dual` cannot be stored — it comes from the translation pane being open — so
 * a paper that should open on 对照 reports 原文 here and
 * {@link readPdfViewModeWithDefault} carries the 对照 intent separately.
 */
export function readPdfViewMode(paperKey: string | null): StoredMode {
	if (!paperKey) return "original";
	const stored = readMap()[normalizePathKey(paperKey)];
	if (stored === "translated" || stored === "original") return stored;
	const carried = legacyDefault();
	return carried === "translated" ? "translated" : "original";
}

/**
 * View a paper should open on, including 对照. A per-paper record wins; papers
 * without one follow the migrated global default, so every not-yet-opened
 * paper opens the way the reader used to read.
 */
export function readPdfViewModeWithDefault(
	paperKey: string | null,
): PdfViewMode {
	if (!paperKey) return "original";
	const stored = readMap()[normalizePathKey(paperKey)];
	if (stored === "translated" || stored === "original") return stored;
	return legacyDefault() ?? "original";
}

export function writePdfViewMode(
	paperKey: string | null,
	mode: StoredMode,
): void {
	if (!paperKey) return;
	const key = normalizePathKey(paperKey);
	// Newest first so the map cannot grow without bound on large vaults.
	const others = Object.entries(readMap()).filter(([entry]) => entry !== key);
	writeJsonStorage(
		KEY,
		Object.fromEntries([[key, mode], ...others.slice(0, 199)]) as Record<
			string,
			StoredMode
		>,
	);
}
