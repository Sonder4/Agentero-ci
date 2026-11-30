import type { PdfAnnotationObject } from "@embedpdf/models";
import { PdfAnnotationSubtype } from "@embedpdf/models";
import type { TrackedAnnotation } from "@embedpdf/plugin-annotation";
import type { AnnotationTransferItem } from "@embedpdf/plugin-annotation/react";
import i18n from "@/i18n";
import { listBridgeMarks } from "@/lib/bridge/marks";
import { isBridgeVaultPath } from "@/lib/bridge/vault-scope";
import { isTauri } from "@/lib/core/tauri";
import {
	dedupeAnnotationItems,
	reviveAnnotationDates,
} from "@/lib/pdf/highlight/annotation-items";
import {
	type HighlightColor,
	highlightColorFromHex,
} from "@/lib/pdf/highlight/palette";
import { sanitizeTranslatedRects } from "@/lib/pdf/highlight/translated-geometry";
import type {
	PdfHighlight,
	PdfTextMarkupAnnoObject,
	PdfTextMarkupKind,
} from "@/lib/pdf/highlight/types";
import {
	ANNOTATIONS_JSON,
	listMarkDirectory,
	MARKS_FOLDER,
	markSelfWrite,
} from "@/lib/pdf/selection/marks-io";
import { joinVaultPath, readVaultFile, writeVaultFile } from "@/lib/vault";

/**
 * Highlights/批注 are stored as EmbedPDF annotations (source of truth) in
 * `papers/<id>/marks/annotations.json` — the `exportAnnotations()` /
 * `importAnnotations()` transfer format. Ask/Translate stay as sibling
 * `marks/<id>.json` files. A legacy root-level `papers/<id>/annotations.json`
 * is migrated into `marks/` on first load.
 */
export const ANNOTATIONS_FILE = ANNOTATIONS_JSON;

/** In-memory fallback when not running under Tauri (browser dev). */
const memoryStore = new Map<string, AnnotationTransferItem[]>();

/** Canonical path: `papers/<id>/marks/annotations.json`. */
function annotationsPath(paperAbsPath: string): string {
	return joinVaultPath(
		joinVaultPath(paperAbsPath, MARKS_FOLDER),
		ANNOTATIONS_FILE,
	);
}

/** Pre-move path: `papers/<id>/annotations.json` (paper root). */
function legacyAnnotationsPath(paperAbsPath: string): string {
	return joinVaultPath(paperAbsPath, ANNOTATIONS_FILE);
}

async function removeFileIfExists(path: string): Promise<void> {
	try {
		const { remove } = await import("@tauri-apps/plugin-fs");
		await remove(path);
	} catch {
		// missing is fine
	}
}

function parseAnnotationItems(raw: string): AnnotationTransferItem[] {
	const parsed = JSON.parse(raw) as unknown;
	if (!Array.isArray(parsed))
		throw new Error(i18n.t("viewer:pdf.annotationLoadFailed"));
	return dedupeAnnotationItems(
		(parsed as AnnotationTransferItem[]).map(reviveAnnotationDates),
	);
}

async function readCanonicalAnnotations(
	paperAbsPath: string,
	entries: string[],
): Promise<AnnotationTransferItem[] | null> {
	if (!entries.includes(MARKS_FOLDER)) return null;
	const names = await listMarkDirectory(
		joinVaultPath(paperAbsPath, MARKS_FOLDER),
	);
	if (!names.includes(ANNOTATIONS_FILE)) return null;
	return parseAnnotationItems(
		await readVaultFile(annotationsPath(paperAbsPath)),
	);
}

export async function readStoredAnnotations(
	paperAbsPath: string,
): Promise<AnnotationTransferItem[] | null> {
	if (!paperAbsPath) return null;
	if (isBridgeVaultPath(paperAbsPath)) {
		const marks = await listBridgeMarks<AnnotationTransferItem>(
			paperAbsPath,
			"annotation",
		);
		return dedupeAnnotationItems(
			[...marks.values()].map((entry) => reviveAnnotationDates(entry.object)),
		);
	}
	if (!isTauri()) {
		const items = memoryStore.get(paperAbsPath);
		return items ? dedupeAnnotationItems(items) : null;
	}

	// A successful directory listing distinguishes absence from unreadable data
	// and also works with remote Vaults. Never fall back past a broken file.
	const entries = await listMarkDirectory(paperAbsPath);
	const items = await readCanonicalAnnotations(paperAbsPath, entries);
	if (items !== null) return items;
	if (!entries.includes(ANNOTATIONS_FILE)) return null;

	const legacy = legacyAnnotationsPath(paperAbsPath);
	const legacyItems = parseAnnotationItems(await readVaultFile(legacy));
	await saveAnnotationItems(paperAbsPath, legacyItems);
	await removeFileIfExists(legacy);
	return legacyItems;
}

export async function loadAnnotationItems(
	paperAbsPath: string,
): Promise<AnnotationTransferItem[]> {
	return (await readStoredAnnotations(paperAbsPath)) ?? [];
}

export async function saveAnnotationItems(
	paperAbsPath: string,
	items: AnnotationTransferItem[],
): Promise<void> {
	if (!paperAbsPath) return;
	const next = dedupeAnnotationItems(items);
	if (!isTauri()) {
		memoryStore.set(paperAbsPath, next);
		return;
	}
	const path = annotationsPath(paperAbsPath);
	await readCanonicalAnnotations(
		paperAbsPath,
		await listMarkDirectory(paperAbsPath),
	);
	markSelfWrite(path);
	await writeVaultFile(path, `${JSON.stringify(next, null, 2)}\n`);
}

/** Text-markup annotations the reader creates and edits (highlight / underline). */
export function isTextMarkupObject(
	obj: PdfAnnotationObject,
): obj is PdfTextMarkupAnnoObject {
	return (
		obj.type === PdfAnnotationSubtype.HIGHLIGHT ||
		obj.type === PdfAnnotationSubtype.UNDERLINE
	);
}

/** Shape carried by a text-markup annotation object. */
export function textMarkupKindOf(
	obj: PdfTextMarkupAnnoObject,
): PdfTextMarkupKind {
	return obj.type === PdfAnnotationSubtype.UNDERLINE
		? "underline"
		: "highlight";
}

/**
 * EmbedPDF keeps a deleted annotation in `byUid` until an async commit purges
 * it, and `getAnnotations()` / `getAnnotationById()` still return it as
 * `commitState: "deleted"` in the meantime (or forever if the commit was
 * dropped). Rendering, hit testing and editors must treat those as gone.
 */
export function isLiveAnnotation(
	annotation: Pick<TrackedAnnotation, "commitState">,
): boolean {
	return annotation.commitState !== "deleted";
}

/** App-specific metadata round-tripped through the annotation `custom` field. */
export type HighlightCustom = {
	app?: string;
	paletteKey?: HighlightColor;
	quote?: string;
	/**
	 * Page-fraction boxes of the translated selection on this annotation's
	 * page. Absent for a highlight made on the English text layer.
	 */
	translatedRects?: PdfHighlight["translatedRects"];
};

export function highlightColorOf(obj: PdfTextMarkupAnnoObject): HighlightColor {
	const custom = (obj.custom ?? {}) as HighlightCustom;
	if (custom.paletteKey) return custom.paletteKey;
	return highlightColorFromHex(obj.strokeColor ?? obj.color);
}

export function highlightQuoteOf(obj: PdfTextMarkupAnnoObject): string {
	const custom = (obj.custom ?? {}) as HighlightCustom;
	return custom.quote?.trim() ?? "";
}

/** Build the PdfHighlight view model that the annotations panel + handle use. */
export function highlightViewFromObject(
	obj: PdfTextMarkupAnnoObject,
	paperPath: string,
): PdfHighlight {
	const iso = (d?: Date) =>
		d instanceof Date ? d.toISOString() : new Date().toISOString();
	const comment = obj.contents?.trim();
	const view: PdfHighlight = {
		version: 1,
		kind: textMarkupKindOf(obj),
		id: obj.id,
		paperPath,
		createdAt: iso(obj.created),
		updatedAt: iso(obj.modified ?? obj.created),
		page: obj.pageIndex + 1,
		rects: [],
		quote: highlightQuoteOf(obj),
		color: highlightColorOf(obj),
	};
	if (comment) view.comment = comment;
	const translated = sanitizeTranslatedRects(
		(obj.custom as HighlightCustom | undefined)?.translatedRects,
	);
	if (translated.length > 0) view.translatedRects = translated;
	return view;
}
