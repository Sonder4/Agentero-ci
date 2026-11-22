/**
 * Typeset geometry for the review's diff view. SyncTeX places a hunk's source
 * lines on a copy's PDF; the shared headless PDFium engine renders bands of
 * that page and reads its characters, so changed words can be marked on the
 * typeset text. Everything here belongs to one build (revision) of a copy;
 * a new build drops it.
 */

import type { PdfDocumentObject } from "@embedpdf/models";
import { diffArrays } from "diff";
import { errorText } from "@/lib/core/error";
import { logger } from "@/lib/core/logger";
import { normalizePath } from "@/lib/core/path";
import { localFileToArrayBuffer } from "@/lib/paper";
import { getHeadlessPdfEngine } from "@/lib/pdf/layout/headless-analyze";
import { syncTexForward } from "@/lib/tex/host";
import { validSyncTexLocation } from "@/lib/tex/synctex-geometry";

/** A box in PDF points, top-left origin. */
export type Box = { x: number; y: number; w: number; h: number };

/** A vertical slice of one page, in points. */
export type Band = { page: number; top: number; bottom: number };

export type PageInfo = {
	width: number;
	height: number;
	/** Left and right edge of the text on this page. */
	left: number;
	right: number;
	chars: { text: string; box: Box }[];
};

export type RenderedBand = { url: string; aspect: number };

/** Builds of one PDF path: the newest revision only. */
type OpenPdf = {
	revision: string;
	doc: Promise<PdfDocumentObject>;
	pages: Map<number, Promise<PageInfo>>;
	bands: Map<string, Promise<RenderedBand | null>>;
	urls: string[];
};

const open = new Map<string, OpenPdf>();
const SCALE = 2;
const MARGIN_PT = 6;

function closePdf(key: string): void {
	const entry = open.get(key);
	if (!entry) return;
	open.delete(key);
	for (const url of entry.urls) URL.revokeObjectURL(url);
	void Promise.all([entry.doc, getHeadlessPdfEngine()])
		.then(([doc, engine]) => engine.closeDocument(doc).toPromise())
		.catch(() => undefined);
}

/** Drop every document and band (the review ended). */
export function clearReviewPdfs(): void {
	for (const key of [...open.keys()]) closePdf(key);
}

function entryFor(pdfPath: string, revision: string): OpenPdf {
	const key = normalizePath(pdfPath);
	const current = open.get(key);
	if (current?.revision === revision) return current;
	if (current) closePdf(key);
	const doc = (async () => {
		const bytes = await localFileToArrayBuffer(pdfPath);
		if (!bytes) throw new Error("the review PDF is missing");
		const engine = await getHeadlessPdfEngine();
		return engine
			.openDocumentBuffer({
				id: `writing-review-${key}-${revision}`,
				content: bytes,
			})
			.toPromise();
	})();
	const entry: OpenPdf = {
		revision,
		doc,
		pages: new Map(),
		bands: new Map(),
		urls: [],
	};
	open.set(key, entry);
	return entry;
}

/** Size, text column and characters of one page (1-based). */
export function pageInfo(
	pdfPath: string,
	revision: string,
	page: number,
): Promise<PageInfo> {
	const entry = entryFor(pdfPath, revision);
	const cached = entry.pages.get(page);
	if (cached) return cached;
	const pending = (async () => {
		const doc = await entry.doc;
		const pdfPage = doc.pages[page - 1];
		if (!pdfPage) throw new Error("the review page is missing");
		const engine = await getHeadlessPdfEngine();
		const glyphs = await engine.getPageGlyphs(doc, pdfPage).toPromise();
		const text = await engine
			.getTextSlices(
				doc,
				glyphs.map((_, charIndex) => ({
					pageIndex: page - 1,
					charIndex,
					charCount: 1,
					rawCharacters: true,
				})),
			)
			.toPromise();
		const chars = glyphs.map((glyph, index) => {
			const origin = glyph.tightOrigin ?? glyph.origin;
			const size = glyph.tightSize ?? glyph.size;
			return {
				text: text[index] ?? "",
				box: { x: origin.x, y: origin.y, w: size.width, h: size.height },
			};
		});
		const { width, height } = pdfPage.size;
		const inked = chars.filter((char) => char.text.trim() && char.box.w > 0);
		const left = inked.length
			? Math.max(0, Math.min(...inked.map((char) => char.box.x)) - MARGIN_PT)
			: 0;
		const right = inked.length
			? Math.min(
					width,
					Math.max(...inked.map((char) => char.box.x + char.box.w)) + MARGIN_PT,
				)
			: width;
		return { width, height, left, right, chars };
	})();
	entry.pages.set(page, pending);
	pending.catch(() => entry.pages.delete(page));
	return pending;
}

/**
 * The band of `pdfPath` that shows lines `first..last` of `sourcePath`, or
 * null when SyncTeX has no position for them (preamble, comments, a file the
 * document does not include).
 */
export async function locateLines(
	pdfPath: string,
	sourcePath: string,
	first: number,
	last: number,
): Promise<Band | null> {
	try {
		const lines = [...new Set([first, last])];
		const found = (
			await Promise.all(
				lines.map((line) =>
					syncTexForward(pdfPath, sourcePath, line, 1).then((matches) =>
						matches.filter(validSyncTexLocation),
					),
				),
			)
		).flat();
		const page = found[0]?.page;
		if (!page) return null;
		const boxes = found.filter((box) => box.page === page);
		return {
			page,
			top: Math.min(...boxes.map((box) => box.y)),
			bottom: Math.max(...boxes.map((box) => box.y + Math.max(box.height, 8))),
		};
	} catch (error) {
		logger.warn("writing review: locate failed", { error: errorText(error) });
		return null;
	}
}

/** Widen a SyncTeX band to whole text lines, using the page's characters. */
export function fitLines(band: Band, info: PageInfo): Band {
	let top = band.top;
	let bottom = band.bottom;
	for (const { text, box } of info.chars) {
		if (!text.trim()) continue;
		const middle = box.y + box.h / 2;
		if (middle < band.top || middle > band.bottom) continue;
		top = Math.min(top, box.y);
		bottom = Math.max(bottom, box.y + box.h);
	}
	return {
		page: band.page,
		top: Math.max(0, top - 2),
		bottom: Math.min(info.height, bottom + 2),
	};
}

/** Render one band of a page across its text column. */
export function renderBand(
	pdfPath: string,
	revision: string,
	band: Band,
): Promise<RenderedBand | null> {
	const entry = entryFor(pdfPath, revision);
	const key = `${band.page}:${band.top.toFixed(1)}:${band.bottom.toFixed(1)}`;
	const cached = entry.bands.get(key);
	if (cached) return cached;
	const pending = (async () => {
		const info = await pageInfo(pdfPath, revision, band.page);
		const height = band.bottom - band.top;
		const width = info.right - info.left;
		if (height <= 0 || width <= 0) return null;
		const doc = await entry.doc;
		const pdfPage = doc.pages[band.page - 1];
		if (!pdfPage) return null;
		const engine = await getHeadlessPdfEngine();
		const blob = await engine
			.renderPageRect(
				doc,
				pdfPage,
				{ origin: { x: info.left, y: band.top }, size: { width, height } },
				{
					scaleFactor: SCALE,
					imageType: "image/png",
					withAnnotations: false,
					withForms: false,
				},
			)
			.toPromise();
		if (open.get(normalizePath(pdfPath)) !== entry) return null;
		const url = URL.createObjectURL(blob);
		entry.urls.push(url);
		return { url, aspect: width / height };
	})().catch((error) => {
		logger.warn("writing review: render failed", { error: errorText(error) });
		return null;
	});
	entry.bands.set(key, pending);
	return pending;
}

type Word = { text: string; boxes: Box[] };

/** Words whose characters sit inside `band`, in reading order. */
function bandWords(info: PageInfo, band: Band): Word[] {
	const words: Word[] = [];
	let current: Word | null = null;
	for (const { text, box } of info.chars) {
		const middle = box.y + box.h / 2;
		const inside = middle >= band.top && middle <= band.bottom;
		const value = text.normalize("NFKC");
		if (!inside || !value.trim() || /[\r\n]/.test(value)) {
			current = null;
			continue;
		}
		if (!current) {
			current = { text: "", boxes: [] };
			words.push(current);
		}
		current.text += value;
		const last = current.boxes.at(-1);
		// Characters on one line merge into one box; a new line starts another.
		if (last && Math.abs(last.y - box.y) < box.h / 2)
			last.w = Math.max(last.w, box.x + box.w - last.x);
		else current.boxes.push({ ...box });
	}
	return words;
}

/** Box as fractions of a band, for an overlay on its image. */
export type Mark = { left: number; top: number; width: number; height: number };

function toMark(box: Box, band: Band, info: PageInfo): Mark {
	const width = info.right - info.left;
	const height = band.bottom - band.top;
	return {
		left: (box.x - info.left) / width,
		top: (box.y - band.top) / height,
		width: box.w / width,
		height: box.h / height,
	};
}

/** Removed words on the before band and added words on the after band. */
export async function wordMarks(options: {
	before: { pdfPath: string; revision: string; band: Band } | null;
	after: { pdfPath: string; revision: string; band: Band } | null;
}): Promise<{ before: Mark[]; after: Mark[] }> {
	const load = async (side: typeof options.before) => {
		if (!side) return null;
		const info = await pageInfo(side.pdfPath, side.revision, side.band.page);
		return { info, band: side.band, words: bandWords(info, side.band) };
	};
	const [before, after] = await Promise.all([
		load(options.before),
		load(options.after),
	]);
	const marks = { before: [] as Mark[], after: [] as Mark[] };
	if (!before || !after) return marks;
	const parts = diffArrays(
		before.words.map((word) => word.text),
		after.words.map((word) => word.text),
	);
	let left = 0;
	let right = 0;
	for (const part of parts) {
		const count = part.count ?? part.value.length;
		if (part.removed) {
			for (const word of before.words.slice(left, left + count))
				for (const box of word.boxes)
					marks.before.push(toMark(box, before.band, before.info));
			left += count;
		} else if (part.added) {
			for (const word of after.words.slice(right, right + count))
				for (const box of word.boxes)
					marks.after.push(toMark(box, after.band, after.info));
			right += count;
		} else {
			left += count;
			right += count;
		}
	}
	return marks;
}
