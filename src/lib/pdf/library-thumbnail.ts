/**
 * First-page covers for the library card view.
 *
 * Rendering is the expensive part: one pdfium render per paper, on a shared
 * background engine (never the viewer's), two at a time. Covers are cached by
 * path + size + mtime, so scrolling back over a grid is free and an edited PDF
 * gets a fresh cover.
 */
import { stat } from "@tauri-apps/plugin-fs";
import { LruCache } from "@/lib/core/lru-cache";
import { normalizeLocalPath } from "@/lib/core/path";
import { findLocalPdfPath, localFileToArrayBuffer } from "@/lib/paper/media";
import { withBackgroundPdfDocument } from "@/lib/pdf/background-engine";

/** A4-ish page rendered at ~520px wide, as JPEG. */
const COVER_WIDTH = 520;
const COVER_HEIGHT = 900;
const COVER_CONCURRENCY = 2;

const covers = new LruCache<string, Blob>(96);

/** Serial queue with a fixed number of slots; jobs never reject. */
let running = 0;
const waiting: (() => Promise<void>)[] = [];

function pump() {
	while (running < COVER_CONCURRENCY) {
		const job = waiting.shift();
		if (!job) return;
		running += 1;
		void job().finally(() => {
			running -= 1;
			pump();
		});
	}
}

function enqueue(job: () => Promise<void>): Promise<void> {
	return new Promise((resolve) => {
		waiting.push(() => job().then(resolve, resolve));
		pump();
	});
}

async function renderCover(paperPath: string, signal: AbortSignal) {
	signal.throwIfAborted();
	const path = await findLocalPdfPath(paperPath);
	if (!path || signal.aborted) return null;
	const info = await stat(normalizeLocalPath(path));
	const key = JSON.stringify([path, info.size, info.mtime?.getTime()]);
	const cached = covers.get(key);
	if (cached) return cached;
	signal.throwIfAborted();
	const content = await localFileToArrayBuffer(path);
	if (!content) return null;
	const cover = await withBackgroundPdfDocument(
		{ id: `library-cover-${crypto.randomUUID()}`, content },
		signal,
		async (engine, document) => {
			const page = document.pages[0];
			if (!page) return null;
			const { width, height } = page.size;
			return engine
				.renderPage(document, page, {
					scaleFactor: Math.min(
						COVER_WIDTH / width,
						COVER_HEIGHT / Math.max(width, height),
					),
					dpr: 1,
					imageType: "image/jpeg",
					imageQuality: 0.85,
					withAnnotations: false,
					withForms: false,
				})
				.toPromise();
		},
	);
	if (cover) covers.set(key, cover);
	return cover;
}

/** Resolves to a JPEG cover, or null when the paper has no readable PDF. */
export function loadLibraryThumbnail(paperPath: string, signal: AbortSignal) {
	return new Promise<Blob | null>((resolve) => {
		void enqueue(async () => {
			resolve(await renderCover(paperPath, signal).catch(() => null));
		});
	});
}
