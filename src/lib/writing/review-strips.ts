/**
 * Typeset strips for the review cards: SyncTeX finds where a hunk's source
 * lines landed in a copy's PDF, and the shared headless PDFium engine renders
 * that band of the page at full width. Strips belong to one build of the
 * copy; a new build drops them.
 */

import type { PdfDocumentObject } from "@embedpdf/models";
import { errorText } from "@/lib/core/error";
import { logger } from "@/lib/core/logger";
import { normalizePath } from "@/lib/core/path";
import { localFileToArrayBuffer } from "@/lib/paper";
import { getHeadlessPdfEngine } from "@/lib/pdf/layout/headless-analyze";
import { syncTexForward } from "@/lib/tex/host";
import { validSyncTexLocation } from "@/lib/tex/synctex-geometry";

export type ReviewStrip = {
	/** 1-based page. */
	page: number;
	url: string;
	/** Width / height of the band, for a stable layout while it loads. */
	aspect: number;
};

/** Points above and below the lines SyncTeX reported. */
const PAD_PT = 8;
const SCALE = 2;

type OpenPdf = { revision: string; doc: Promise<PdfDocumentObject> };

const open = new Map<string, OpenPdf>();
const strips = new Map<string, Promise<ReviewStrip | null>>();
const urls = new Map<string, string[]>();

function closePdf(key: string): void {
	const entry = open.get(key);
	open.delete(key);
	for (const url of urls.get(key) ?? []) URL.revokeObjectURL(url);
	urls.delete(key);
	for (const stripKey of [...strips.keys()])
		if (stripKey.startsWith(`${key}\n`)) strips.delete(stripKey);
	if (!entry) return;
	void Promise.all([entry.doc, getHeadlessPdfEngine()])
		.then(([doc, engine]) => engine.closeDocument(doc).toPromise())
		.catch(() => undefined);
}

/** Drop every strip and document (the review ended). */
export function clearReviewStrips(): void {
	for (const key of [...open.keys()]) closePdf(key);
}

function documentFor(pdfPath: string, revision: string) {
	const key = normalizePath(pdfPath);
	const current = open.get(key);
	if (current?.revision === revision) return current.doc;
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
	open.set(key, { revision, doc });
	return doc;
}

/**
 * The band of `pdfPath` that shows lines `first..last` of `sourcePath`, or
 * null when SyncTeX has no position for them (preamble, comments, a file the
 * document does not include).
 */
export function reviewStrip(options: {
	pdfPath: string;
	/** Changes with every build of this PDF. */
	revision: string;
	sourcePath: string;
	first: number;
	last: number;
}): Promise<ReviewStrip | null> {
	const key = normalizePath(options.pdfPath);
	const stripKey = `${key}\n${options.revision}\n${normalizePath(options.sourcePath)}:${options.first}-${options.last}`;
	const cached = strips.get(stripKey);
	if (cached) return cached;
	const pending = renderStrip(options, key).catch((error) => {
		logger.warn("writing review: strip failed", { error: errorText(error) });
		return null;
	});
	strips.set(stripKey, pending);
	return pending;
}

async function renderStrip(
	options: Parameters<typeof reviewStrip>[0],
	key: string,
): Promise<ReviewStrip | null> {
	const lines = [...new Set([options.first, options.last])];
	const found = (
		await Promise.all(
			lines.map((line) =>
				syncTexForward(options.pdfPath, options.sourcePath, line, 1).then(
					(matches) => matches.filter(validSyncTexLocation),
				),
			),
		)
	).flat();
	const page = found[0]?.page;
	if (!page) return null;
	const boxes = found.filter((box) => box.page === page);
	const doc = await documentFor(options.pdfPath, options.revision);
	const pdfPage = doc.pages[page - 1];
	if (!pdfPage) return null;
	const { width, height } = pdfPage.size;
	const top = Math.max(0, Math.min(...boxes.map((box) => box.y)) - PAD_PT);
	const bottom = Math.min(
		height,
		Math.max(...boxes.map((box) => box.y + Math.max(box.height, 10))) + PAD_PT,
	);
	if (bottom <= top) return null;
	const engine = await getHeadlessPdfEngine();
	const blob = await engine
		.renderPageRect(
			doc,
			pdfPage,
			{
				origin: { x: 0, y: top },
				size: { width, height: bottom - top },
			},
			{
				scaleFactor: SCALE,
				imageType: "image/png",
				withAnnotations: false,
				withForms: false,
			},
		)
		.toPromise();
	if (open.get(key)?.revision !== options.revision) return null;
	const url = URL.createObjectURL(blob);
	urls.set(key, [...(urls.get(key) ?? []), url]);
	return { page, url, aspect: width / (bottom - top) };
}
