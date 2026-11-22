/**
 * The review's diff view as a list of segments, laid out like a code diff on
 * the typeset paper: a few lines of unchanged context from the work copy's
 * PDF, then each change as its before band (base copy) and after band (work
 * copy), with longer unchanged stretches folded into a gap that can expand.
 * Changes SyncTeX cannot place (preamble, a file the document does not
 * include) are listed afterwards as LaTeX only.
 */

import type { ReviewHunk, ReviewSnapshot } from "@/lib/core/bindings";
import { joinPath } from "@/lib/core/path";
import {
	type Band,
	fitLines,
	locateLines,
	type PageInfo,
	pageInfo,
} from "@/lib/writing/review-pdf";

/** Unchanged lines shown above and below a change, as in a code diff. */
export const CONTEXT_LINES = 3;

export type PdfRef = { pdfPath: string; revision: string };

export type ReviewChange = {
	hunk: ReviewHunk;
	number: number;
	before: Band | null;
	after: Band | null;
};

export type ReviewSegment =
	| { kind: "context"; key: string; band: Band }
	| { kind: "gap"; key: string; lines: number; band: Band | null; page: number }
	| { kind: "change"; key: string; change: ReviewChange }
	| { kind: "source"; key: string; change: ReviewChange };

type Line = { top: number; bottom: number };

/** Text lines of a page, top to bottom. */
function linesOf(info: PageInfo): Line[] {
	const lines: Line[] = [];
	const boxes = info.chars
		.filter((char) => char.text.trim() && char.box.h > 0)
		.map((char) => char.box)
		.sort((a, b) => a.y - b.y);
	for (const box of boxes) {
		const last = lines.at(-1);
		const middle = box.y + box.h / 2;
		if (last && middle <= last.bottom) {
			last.bottom = Math.max(last.bottom, box.y + box.h);
			last.top = Math.min(last.top, box.y);
		} else lines.push({ top: box.y, bottom: box.y + box.h });
	}
	return lines;
}

function lineCount(text: string): number {
	return text ? text.replace(/\n$/, "").split("\n").length : 0;
}

function lineRange(
	hunk: ReviewHunk,
	side: "before" | "after",
): [number, number] {
	const start = Math.max(
		1,
		side === "before" ? hunk.beforeStart : hunk.afterStart,
	);
	const count = lineCount(side === "before" ? hunk.before : hunk.after);
	return [start, start + Math.max(0, count - 1)];
}

async function place(
	pdf: PdfRef,
	sourcePath: string,
	[first, last]: [number, number],
): Promise<Band | null> {
	const band = await locateLines(pdf.pdfPath, sourcePath, first, last);
	if (!band) return null;
	return fitLines(band, await pageInfo(pdf.pdfPath, pdf.revision, band.page));
}

/** Where a change sits in the work copy: its after band, or for a deletion the line that follows it. */
async function anchorOf(
	change: ReviewChange,
	work: PdfRef,
	workSource: string,
): Promise<Band | null> {
	if (change.after) return change.after;
	const line = Math.max(1, change.hunk.afterStart);
	const band = await place(work, workSource, [line, line]);
	return band ? { ...band, bottom: band.top } : null;
}

export async function buildReviewLayout(options: {
	task: ReviewSnapshot;
	base: PdfRef;
	work: PdfRef;
	baseDir: string;
	workDir: string;
}): Promise<ReviewSegment[]> {
	const { task, base, work } = options;
	const changes = await Promise.all(
		task.hunks.map(async (hunk, index) => {
			const baseSource = joinPath(options.baseDir, hunk.path);
			const workSource = joinPath(options.workDir, hunk.path);
			const change: ReviewChange = {
				hunk,
				number: index + 1,
				before:
					hunk.created || !hunk.before
						? null
						: await place(base, baseSource, lineRange(hunk, "before")),
				after: hunk.after
					? await place(work, workSource, lineRange(hunk, "after"))
					: null,
			};
			const anchor =
				change.before || change.after
					? await anchorOf(change, work, workSource)
					: null;
			return { change, anchor };
		}),
	);

	const placed = changes
		.filter((entry) => entry.anchor)
		.sort(
			(a, b) =>
				(a.anchor?.page ?? 0) - (b.anchor?.page ?? 0) ||
				(a.anchor?.top ?? 0) - (b.anchor?.top ?? 0),
		);
	const segments: ReviewSegment[] = [];
	const pages = new Map<number, Line[]>();
	const linesOn = async (page: number) => {
		const cached = pages.get(page);
		if (cached) return cached;
		const lines = linesOf(await pageInfo(work.pdfPath, work.revision, page));
		pages.set(page, lines);
		return lines;
	};
	const band = (page: number, lines: Line[]): Band | null => {
		const first = lines[0];
		const last = lines.at(-1);
		return first && last
			? { page, top: first.top - 2, bottom: last.bottom + 2 }
			: null;
	};
	const pushContext = (key: string, value: Band | null) => {
		if (value && value.bottom > value.top)
			segments.push({ kind: "context", key, band: value });
	};

	let previous: { page: number; bottom: number } | null = null;
	for (const { change, anchor } of placed) {
		if (!anchor) continue;
		const lines = await linesOn(anchor.page);
		const top = anchor.top;
		const key = change.hunk.id;
		const above = lines.filter((line) => line.bottom <= top + 1);
		if (previous && previous.page === anchor.page) {
			const prior = previous.bottom;
			const between = above.filter((line) => line.top >= prior - 1);
			if (between.length <= CONTEXT_LINES * 2) {
				pushContext(`${key}:between`, band(anchor.page, between));
			} else {
				pushContext(
					`${key}:after-previous`,
					band(anchor.page, between.slice(0, CONTEXT_LINES)),
				);
				const hidden = between.slice(CONTEXT_LINES, -CONTEXT_LINES);
				segments.push({
					kind: "gap",
					key: `${key}:gap`,
					lines: hidden.length,
					band: band(anchor.page, hidden),
					page: anchor.page,
				});
				pushContext(
					`${key}:before`,
					band(anchor.page, between.slice(-CONTEXT_LINES)),
				);
			}
		} else {
			if (previous) {
				const prior = previous;
				const rest = (await linesOn(prior.page)).filter(
					(line) => line.top >= prior.bottom - 1,
				);
				pushContext(
					`${key}:after-previous`,
					band(prior.page, rest.slice(0, CONTEXT_LINES)),
				);
			}
			segments.push({
				kind: "gap",
				key: `${key}:gap`,
				lines: 0,
				band: null,
				page: anchor.page,
			});
			pushContext(
				`${key}:before`,
				band(anchor.page, above.slice(-CONTEXT_LINES)),
			);
		}
		segments.push({ kind: "change", key, change });
		previous = { page: anchor.page, bottom: anchor.bottom };
	}
	if (previous) {
		const prior = previous;
		const rest = (await linesOn(prior.page)).filter(
			(line) => line.top >= prior.bottom - 1,
		);
		pushContext("end", band(prior.page, rest.slice(0, CONTEXT_LINES)));
	}
	for (const { change, anchor } of changes)
		if (!anchor) segments.push({ kind: "source", key: change.hunk.id, change });
	return segments;
}
