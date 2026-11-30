/**
 * A reader's stop ends every full-text translation of the paper, not only the
 * job id the viewer happens to hold: another window, a restored pane or an
 * earlier entry may have queued the one that is actually running.
 */
import { commands } from "@/lib/core/bindings";
import { callApiResult } from "@/lib/core/ipc";
import { logger } from "@/lib/core/logger";
import { normalizePath, sameRelPaperPath } from "@/lib/core/path";
import { abortLocalTaskExecutor } from "@/lib/core/tasks";
import { isTauri } from "@/lib/core/tauri";

/**
 * Abort local executors right away and send `job_cancel` for each queued or
 * running `layoutTranslate` job of the paper, including ids held by the pane.
 */
export async function stopPaperTranslationJobs(options: {
	vaultPath: string;
	paperPath: string;
	knownJobIds?: readonly string[];
	source: string;
}): Promise<number> {
	const known = new Set(options.knownJobIds ?? []);
	let local = 0;
	for (const id of known) if (abortLocalTaskExecutor(id)) local += 1;
	if (!isTauri() || options.vaultPath.startsWith("remote:")) return 0;
	const cancel = async (jobId: string) => {
		try {
			const accepted = await callApiResult(() => commands.jobCancel(jobId));
			logger.info("pdf.translate.stop.job", {
				jobId,
				result: accepted ? "cancelled" : "already-terminal-or-missing",
			});
		} catch {
			logger.warn("pdf.translate.stop.job", { jobId, result: "ipc-failed" });
		}
	};
	const cancellations = [...known].map(cancel);
	let cancelled = 0;
	try {
		const jobs = await callApiResult(() =>
			commands.jobList({
				vaultPath: options.vaultPath,
				path: options.paperPath,
			}),
		);
		for (const job of jobs) {
			if (job.kind !== "layoutTranslate") continue;
			if (job.state !== "queued" && job.state !== "running") continue;
			if (!sameRelPaperPath(job.paperPath, options.paperPath)) continue;
			if (
				![job.vaultPath, job.vaultId].some(
					(path) =>
						path && normalizePath(path) === normalizePath(options.vaultPath),
				)
			)
				continue;
			if (abortLocalTaskExecutor(job.id)) local += 1;
			if (!known.has(job.id)) cancellations.push(cancel(job.id));
			cancelled += 1;
		}
	} catch {
		logger.warn("pdf.translate.stop failed", {
			source: options.source,
			result: "list-failed",
		});
	}
	await Promise.all(cancellations);
	logger.info("pdf.translate.stop", {
		source: options.source,
		jobs: cancelled,
		known: known.size,
		local,
	});
	return cancelled;
}
