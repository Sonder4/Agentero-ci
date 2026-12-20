/** Shared document execution: local prepared items, Host snapshots across windows. */
import {
	commands,
	events,
	type JobSnapshot,
	type Json,
} from "@/lib/core/bindings";
import { callApiResult } from "@/lib/core/ipc";
import { logger } from "@/lib/core/logger";
import { normalizePath, sameRelPaperPath } from "@/lib/core/path";
import type { TaskReportArgs } from "@/lib/core/tasks";
import { isTauri } from "@/lib/core/tauri";
import type { LayoutCompletenessWarning } from "@/lib/pdf/layout/completeness";
import type { LayoutTranslateCacheKey } from "@/lib/pdf/layout/layout-translate";
import type { LayoutTranslateItem } from "@/lib/pdf/layout/types";

export type TranslationSnapshot = {
	cacheKey: LayoutTranslateCacheKey;
	items: LayoutTranslateItem[];
	revision: number;
	fromCache?: boolean;
	cacheOnly?: boolean;
	layoutWarnings?: LayoutCompletenessWarning[];
	layoutPageCount?: number | null;
};
const localSnapshots = new Map<string, TranslationSnapshot>();
const listeners = new Set<
	(jobId: string, snapshot: TranslationSnapshot) => void
>();

function isLive(job: JobSnapshot): boolean {
	return job.state === "queued" || job.state === "running";
}

function jobCacheKey(
	job: JobSnapshot,
): Partial<LayoutTranslateCacheKey> | null {
	const params = job.params;
	if (!params || typeof params !== "object" || Array.isArray(params))
		return null;
	const value = (params as { cacheKey?: unknown }).cacheKey;
	if (!value || typeof value !== "object" || Array.isArray(value)) return null;
	return value as Partial<LayoutTranslateCacheKey>;
}

function sameJobCacheKey(
	job: JobSnapshot,
	expected: LayoutTranslateCacheKey,
): boolean {
	const actual = jobCacheKey(job);
	return (
		!actual ||
		(actual.providerId === expected.providerId &&
			actual.sourceLang === expected.sourceLang &&
			actual.targetLang === expected.targetLang &&
			actual.serviceKey === expected.serviceKey)
	);
}

export function translationSnapshot(
	job: JobSnapshot,
): TranslationSnapshot | null {
	const wire = (job.params as { layoutTranslate?: TranslationSnapshot } | null)
		?.layoutTranslate;
	const local = localSnapshots.get(job.id);
	return local && local.revision >= (wire?.revision ?? 0)
		? local
		: (wire ?? null);
}

/** Keep character IR in the executor; transport only translation state. */
export function createTranslationPublisher(
	report: (args: TaskReportArgs) => Promise<void>,
	jobId: string,
) {
	let revision = 0;
	let fromCache: boolean | undefined;
	let cacheOnly: boolean | undefined;
	let layoutWarnings: LayoutCompletenessWarning[] | undefined;
	let layoutPageCount: number | null | undefined;
	let pending: TranslationSnapshot | null = null;
	let timer: ReturnType<typeof setTimeout> | undefined;
	let tail = Promise.resolve();
	const flush = () => {
		if (timer) clearTimeout(timer);
		timer = undefined;
		const snapshot = pending;
		pending = null;
		if (snapshot) {
			const items = snapshot.items.map(
				({
					reflow: _ir,
					reflowPreview: _preview,
					reflowPreviewSources: _previewSources,
					reflowLayout: _layout,
					...item
				}) => item,
			);
			tail = tail.then(() =>
				report({
					params: {
						layoutTranslate: { ...snapshot, items },
					} as unknown as Json,
				}),
			);
		}
		return tail;
	};
	return {
		publish(
			cacheKey: LayoutTranslateCacheKey,
			items: LayoutTranslateItem[],
			layout?: {
				warnings: LayoutCompletenessWarning[];
				pageCount: number | null;
			},
		) {
			if (layout) {
				layoutWarnings = layout.warnings;
				layoutPageCount = layout.pageCount;
			}
			fromCache ??= items.some((item) => Boolean(item.translated?.trim()));
			cacheOnly ??= items.every(
				(item) => item.status === "done" && Boolean(item.translated?.trim()),
			);
			const snapshot = {
				cacheKey,
				items,
				revision: ++revision,
				fromCache,
				cacheOnly,
				layoutWarnings,
				layoutPageCount,
			};
			localSnapshots.set(jobId, snapshot);
			for (const listener of listeners) listener(jobId, snapshot);
			pending = snapshot;
			timer ??= setTimeout(() => {
				void flush();
			}, 100);
		},
		flush,
		dispose() {
			if (timer) clearTimeout(timer);
			localSnapshots.delete(jobId);
		},
	};
}

/** Listen before querying/enqueueing, so a fast job cannot finish between them. */
export async function observePaperTranslation(options: {
	vaultPath: string;
	paperPath: string;
	start: boolean;
	/** Keep watching after the job this pane started reaches a terminal state. */
	followFuture?: boolean;
	force?: boolean;
	forceLayout?: boolean;
	cacheKey: LayoutTranslateCacheKey;
	/** Gap-fill from the partial-translation action. Omitted for a full run. */
	purpose?: "complete";
	signal: AbortSignal;
	onUpdate: (job: JobSnapshot, snapshot: TranslationSnapshot | null) => void;
	onJob?: (jobId: string) => void;
}): Promise<{ jobId: string | null; dispose: () => void } | null> {
	if (!isTauri() || options.signal.aborted) return null;
	let jobId: string | null = null;
	let current: JobSnapshot | null = null;
	const seen = new Map<string, JobSnapshot>();
	const followFuture = !options.start || options.followFuture;
	const seenLive = new Set<string>();
	let ready = false;
	const matches = (job: JobSnapshot) =>
		job.kind === "layoutTranslate" &&
		sameRelPaperPath(job.paperPath, options.paperPath) &&
		sameJobCacheKey(job, options.cacheKey) &&
		[job.vaultPath, job.vaultId].some(
			(path) =>
				path && normalizePath(path) === normalizePath(options.vaultPath),
		);
	const accept = (job: JobSnapshot) => {
		if (!matches(job) || options.signal.aborted) return;
		if (!ready) {
			seen.set(job.id, job);
			if (isLive(job)) seenLive.add(job.id);
			return;
		}
		if (
			followFuture &&
			isLive(job) &&
			job.id !== jobId &&
			(!current || !isLive(current))
		) {
			jobId = job.id;
			current = null;
			options.onJob?.(job.id);
		}
		if (job.id !== jobId) return;
		if (current && !isLive(current) && isLive(job)) return;
		current = job;
		options.onUpdate(job, translationSnapshot(job));
	};
	const localListener = (id: string, snapshot: TranslationSnapshot) => {
		if (current && id === jobId && !options.signal.aborted)
			options.onUpdate(current, snapshot);
	};
	listeners.add(localListener);
	let off: (() => void) | undefined;
	const dispose = () => {
		off?.();
		listeners.delete(localListener);
		options.signal.removeEventListener("abort", dispose);
	};
	options.signal.addEventListener("abort", dispose, { once: true });
	try {
		off = await events.jobChanged.listen(({ payload }) => accept(payload.job));
		if (options.signal.aborted) {
			dispose();
			return null;
		}
		const job = options.start
			? await callApiResult(() =>
					commands.jobLayoutTranslateEnqueue({
						vaultPath: options.vaultPath,
						path: options.paperPath,
						lane: "focus",
						force: options.force ?? false,
						forceLayout: options.forceLayout ?? false,
						purpose: options.purpose ?? null,
						cacheKey: options.cacheKey,
					}),
				)
			: (
					await callApiResult(() =>
						commands.jobList({
							vaultPath: options.vaultPath,
							path: options.paperPath,
						}),
					)
				).find((job) => matches(job) && isLive(job));
		if (options.start && job) {
			logger.info("pdf.translate.enqueue", {
				jobId: job.id,
				state: job.state,
				dependencies: job.dependsOn.length,
			});
			options.onJob?.(job.id);
		}
		if (options.signal.aborted || (options.start && !job)) {
			dispose();
			return null;
		}
		ready = true;
		const initial =
			job ?? [...seen.values()].find((event) => seenLive.has(event.id));
		if (initial) {
			jobId = initial.id;
			if (!options.start) options.onJob?.(initial.id);
			accept(seen.get(initial.id) ?? initial);
		}
		seen.clear();
		seenLive.clear();
		return { jobId, dispose };
	} catch (error) {
		dispose();
		throw error;
	}
}
