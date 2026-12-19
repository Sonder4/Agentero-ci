import type { PdfDocumentObject, PdfEngine } from "@embedpdf/models";
import { logger } from "@/lib/core/logger";
import { createPdfEngine, destroyPdfEngine, disposePdfEngine } from "./engine";

/**
 * Shared PDF engines for work that is not a viewer: library cover
 * thumbnails, citation scanning, layout analysis. The viewer keeps its own
 * engine so a background render can never delay a page the reader is waiting
 * for.
 *
 * Holders are counted: the engine is created on first use and destroyed after
 * a short idle gap, so browsing a library does not leave a worker running.
 */
const IDLE_MS = 15_000;
type EngineSlot = {
	instance?: {
		pending: Promise<PdfEngine>;
		holders: number;
		idle?: ReturnType<typeof setTimeout>;
	};
};
const background: EngineSlot = {};
// A stalled reflow build may discard its engine. Layout must keep its own
// document alive until the registry has closed it, including on cancellation.
const layout: EngineSlot = {};

export function acquireBackgroundPdfEngine(signal?: AbortSignal) {
	return acquireEngine(background, signal);
}

export function acquireLayoutPdfEngine(signal?: AbortSignal) {
	return acquireEngine(layout, signal);
}

async function acquireEngine(slot: EngineSlot, signal?: AbortSignal) {
	signal?.throwIfAborted();
	slot.instance ??= { pending: createPdfEngine(), holders: 0 };
	const current = slot.instance;
	clearTimeout(current.idle);
	current.holders += 1;
	let released = false;
	const release = () => {
		if (released) return;
		released = true;
		current.holders -= 1;
		if (current.holders || slot.instance !== current) return;
		current.idle = setTimeout(() => {
			if (current.holders || slot.instance !== current) return;
			slot.instance = undefined;
			void current.pending.then((engine) => {
				disposePdfEngine(engine);
				logger.debug("pdf.background.engine released");
			});
		}, IDLE_MS);
	};
	try {
		const engine = await current.pending.catch((error: unknown) => {
			if (slot.instance === current) slot.instance = undefined;
			throw error;
		});
		signal?.throwIfAborted();
		return {
			engine,
			release,
			isCurrent: () => slot.instance === current,
			discard: () => {
				if (slot.instance !== current) return;
				clearTimeout(current.idle);
				slot.instance = undefined;
				destroyPdfEngine(engine);
			},
		};
	} catch (error) {
		release();
		throw error;
	}
}

export async function withBackgroundPdfDocument<T>(
	file: Parameters<PdfEngine["openDocumentBuffer"]>[0],
	signal: AbortSignal | undefined,
	run: (engine: PdfEngine, doc: PdfDocumentObject) => Promise<T>,
): Promise<T> {
	const { engine, release } = await acquireBackgroundPdfEngine(signal);
	try {
		const document = await engine.openDocumentBuffer(file).toPromise();
		try {
			signal?.throwIfAborted();
			return await run(engine, document);
		} finally {
			await engine
				.closeDocument(document)
				.toPromise()
				.catch(() => undefined);
		}
	} finally {
		release();
	}
}
