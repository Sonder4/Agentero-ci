/**
 * Writing review (Papilot M1): the Agent edits a copy of the project, the
 * author reviews each change as typeset strips of the base and work copies,
 * and applies the accepted ones. The Host owns the copies and the hunks
 * (`features/writing/review`); this store mirrors one task per window,
 * builds both copies with the project's engine and keeps the author's notes
 * until the next message carries them to the Agent.
 */

import { createStore } from "zustand/vanilla";
import i18n from "@/i18n";
import { presentAgentComposer } from "@/lib/agent/composer-focus";
import { setPendingAgentComposerPrompt } from "@/lib/agent/composer-seed";
import { isBackgroundTaskCancelledError } from "@/lib/core/background-tasks";
import {
	commands,
	events,
	type ReviewDecision,
	type ReviewHunk,
	type ReviewSnapshot,
} from "@/lib/core/bindings";
import { errorText } from "@/lib/core/error";
import { callApi } from "@/lib/core/ipc";
import { logger } from "@/lib/core/logger";
import { notifyError, notifySuccess } from "@/lib/core/notify";
import { dirnameOf, joinPath, normalizePath } from "@/lib/core/path";
import { enqueueTaskSettled } from "@/lib/core/tasks";
import {
	beginTexBuild,
	ensureTexBuildEvents,
	finishTexBuild,
	texBuildStore,
} from "@/lib/tex/build-state";
import { texBuildOptions } from "@/lib/tex/config";
import { getVaultPath, vaultStore } from "@/lib/vault/store";
import { engineChoiceForRoot } from "@/lib/workspace/tex-compile";
import { flushAllTextEditors } from "@/lib/workspace/text-editor-flush";
import { clearReviewStrips } from "@/lib/writing/review-strips";

export type ReviewSide = "base" | "work";
export type ReviewBuild = "idle" | "running" | "succeeded" | "failed";
/** The project panel shows the manuscript PDF or the review's changes. */
export type ProjectView = "pdf" | "changes";

type ReviewState = {
	task: ReviewSnapshot | null;
	/** Finished-turn count when this window last sent a review turn. */
	pendingTurn: number | null;
	builds: Record<ReviewSide, ReviewBuild>;
	/** Bumped by every successful build of a copy; strips follow it. */
	revisions: Record<ReviewSide, number>;
	/** Round the work copy was last built for. */
	builtRound: number | null;
	selectedHunkId: string | null;
	/** Notes per hunk id, sent with the next message; ids belong to one round. */
	comments: Record<string, string>;
	view: ProjectView;
	starting: boolean;
};

const initialState: ReviewState = {
	task: null,
	pendingTurn: null,
	builds: { base: "idle", work: "idle" },
	revisions: { base: 0, work: 0 },
	builtRound: null,
	selectedHunkId: null,
	comments: {},
	view: "pdf",
	starting: false,
};

export const reviewStore = createStore<ReviewState>(() => initialState);

const CALL = { fallback: "writing review failed" };

let unlisten: Promise<() => void> | null = null;

function reset(): void {
	clearReviewStrips();
	reviewStore.setState(initialState);
}

function ensureReviewEvents(): void {
	if (unlisten) return;
	// The Host drops this window's tasks when it leaves the Vault.
	vaultStore.subscribe((state, previous) => {
		if (state.vaultPath !== previous.vaultPath && reviewStore.getState().task)
			reset();
	});
	unlisten = events.writingReviewChanged
		.listen((event) => receive(event.payload))
		.catch((error) => {
			unlisten = null;
			logger.warn("writing review: listen failed", {
				error: errorText(error),
			});
			return () => {};
		});
}

/** Keep the newest snapshot of the current task, then follow its round. */
function receive(next: ReviewSnapshot): void {
	const state = reviewStore.getState();
	if (!state.task || state.task.taskId !== next.taskId) return;
	if (next.seq < state.task.seq) return;
	const roundChanged = next.round !== state.task.round;
	const turnEnded =
		state.pendingTurn !== null && next.turns > state.pendingTurn;
	reviewStore.setState({
		task: next,
		...(turnEnded ? { pendingTurn: null } : {}),
		...(roundChanged ? { comments: {}, selectedHunkId: null } : {}),
		// A finished round opens on its changes, as Papilot does.
		...(turnEnded && next.hunks.length ? { view: "changes" as const } : {}),
	});
	if (turnEnded) {
		logger.info("writing review: turn ended", {
			round: next.round,
			hunks: next.hunks.length,
		});
		if (next.hunks.length === 0)
			notifySuccess(i18n.t("sidebar:writing.review.noChanges"));
	}
	if (next.round !== reviewStore.getState().builtRound && next.hunks.length)
		void buildReviewCopy("work");
}

/** Task id for the next Agent turn, when a review is open in this window. */
export function reviewTurnTaskId(): string | undefined {
	return reviewStore.getState().task?.taskId;
}

/** The Host accepted a review turn; its end arrives as a snapshot. */
export function noteReviewTurnStarted(taskId: string): void {
	const task = reviewStore.getState().task;
	if (task?.taskId !== taskId) return;
	reviewStore.setState({ pendingTurn: task.turns, comments: {} });
}

export function setProjectView(view: ProjectView): void {
	reviewStore.setState({ view });
}

/** Copy the project of `sourcePath` and point the Agent composer at the copy. */
export async function startWritingReview(sourcePath: string): Promise<void> {
	const vault = getVaultPath();
	if (!vault || reviewStore.getState().starting) return;
	ensureReviewEvents();
	reviewStore.setState({ starting: true });
	try {
		await flushAllTextEditors();
		const previous = reviewStore.getState().task;
		if (previous) await cancelQuietly(previous.taskId);
		clearReviewStrips();
		const task = await callApi(
			() => commands.writingReviewStart(vault, sourcePath),
			CALL,
		);
		reviewStore.setState({ ...initialState, task });
		logger.info("writing review: started", { round: task.round });
		presentAgentComposer();
		await buildReviewCopy("base");
	} catch (error) {
		notifyError(errorText(error));
	} finally {
		reviewStore.setState({ starting: false });
	}
}

export async function refreshWritingReview(): Promise<void> {
	const task = reviewStore.getState().task;
	if (!task) return;
	try {
		receive(await callApi(() => commands.writingReviewGet(task.taskId), CALL));
	} catch (error) {
		notifyError(errorText(error));
	}
}

export async function decideReviewHunk(
	hunkId: string,
	decision: ReviewDecision,
): Promise<void> {
	const task = reviewStore.getState().task;
	if (!task) return;
	try {
		receive(
			await callApi(
				() =>
					commands.writingReviewDecide(
						task.taskId,
						task.round,
						hunkId,
						decision,
					),
				CALL,
			),
		);
	} catch (error) {
		notifyError(errorText(error));
		void refreshWritingReview();
	}
}

/** Accept or reject every change of this round that differs. */
export async function decideAllReviewHunks(
	decision: ReviewDecision,
): Promise<void> {
	const task = reviewStore.getState().task;
	if (!task) return;
	for (const hunk of task.hunks) {
		if (hunk.decision === decision) continue;
		await decideReviewHunk(hunk.id, decision);
		if (reviewStore.getState().task?.round !== task.round) return;
	}
}

/** Write the accepted hunks into the Vault. Editors are saved first. */
export async function applyWritingReview(): Promise<boolean> {
	const task = reviewStore.getState().task;
	if (!task) return false;
	try {
		await flushAllTextEditors();
		const next = await callApi(
			() =>
				commands.writingReviewApply(task.taskId, task.round, task.baseRevision),
			CALL,
		);
		logger.info("writing review: applied", {
			round: task.round,
			left: next.hunks.length,
		});
		notifySuccess(i18n.t("sidebar:writing.review.applied"));
		receive(next);
		if (!next.hunks.length) setProjectView("pdf");
		// The base copy now holds the applied text.
		void buildReviewCopy("base");
		return true;
	} catch (error) {
		notifyError(errorText(error));
		void refreshWritingReview();
		return false;
	}
}

async function cancelQuietly(taskId: string): Promise<void> {
	try {
		await callApi(() => commands.writingReviewCancel(taskId), CALL);
	} catch (error) {
		logger.warn("writing review: cancel failed", { error: errorText(error) });
	}
}

export async function cancelWritingReview(): Promise<void> {
	const task = reviewStore.getState().task;
	if (!task) return;
	reset();
	await cancelQuietly(task.taskId);
	logger.info("writing review: cancelled");
}

/** Root file of one copy. */
export function reviewRoot(task: ReviewSnapshot, side: ReviewSide): string {
	return side === "base" ? task.baseRoot : task.workRoot;
}

/** Project folder of one copy. */
export function reviewCopyDir(task: ReviewSnapshot, side: ReviewSide): string {
	return side === "work"
		? task.workDir
		: joinPath(dirnameOf(task.workDir), "base");
}

/**
 * Build one copy with the real project's engine. The copy has no project
 * settings of its own, so the PDF lands beside its root file.
 */
export async function buildReviewCopy(side: ReviewSide): Promise<boolean> {
	const task = reviewStore.getState().task;
	const vault = getVaultPath();
	if (!task || !vault) return false;
	const root = reviewRoot(task, side);
	const round = task.round;
	const current = () => reviewStore.getState().task?.taskId === task.taskId;
	const setBuild = (status: ReviewBuild) => {
		if (!current()) return;
		reviewStore.setState((state) => ({
			builds: { ...state.builds, [side]: status },
			...(side === "work" && status === "running" ? { builtRound: round } : {}),
			...(status === "succeeded"
				? {
						revisions: {
							...state.revisions,
							[side]: state.revisions[side] + 1,
						},
					}
				: {}),
		}));
	};
	setBuild("running");
	let engine: string | null = null;
	try {
		engine = (await engineChoiceForRoot(task.rootPath)).engineId;
	} catch {
		engine = null;
	}
	if (!engine) {
		setBuild("failed");
		notifyError(i18n.t("sidebar:fileTree.noLatexEngine"));
		return false;
	}
	await ensureTexBuildEvents();
	beginTexBuild(root);
	try {
		await enqueueTaskSettled({
			kind: "latexCompile",
			vaultPath: vault,
			path: root,
			lane: "focus",
			force: true,
			params: { engine, build: texBuildOptions(root, "force") },
		});
		finishTexBuild(root, "succeeded");
	} catch (error) {
		finishTexBuild(
			root,
			isBackgroundTaskCancelledError(error) ? "cancelled" : "failed",
			isBackgroundTaskCancelledError(error) ? undefined : errorText(error),
		);
	}
	const ok =
		texBuildStore.getState().byRoot[normalizePath(root)]?.status ===
		"succeeded";
	setBuild(ok ? "succeeded" : "failed");
	logger.info("writing review: build", { side, round, ok });
	return ok;
}

/** PDF of one copy's last build. */
export function reviewPdfPath(
	task: ReviewSnapshot,
	side: ReviewSide,
): string | null {
	return (
		texBuildStore.getState().byRoot[normalizePath(reviewRoot(task, side))]
			?.result?.pdfPath ?? null
	);
}

export function setReviewComment(hunkId: string, text: string): void {
	reviewStore.setState((state) => {
		const comments = { ...state.comments };
		if (text) comments[hunkId] = text;
		else delete comments[hunkId];
		return { comments };
	});
}

export function selectReviewHunk(hunkId: string | null): void {
	reviewStore.setState({ selectedHunkId: hunkId });
}

/** "main.tex:29" with the section when the Host found one. */
export function reviewHunkPlace(hunk: ReviewHunk): string {
	const line = `${hunk.path}:${Math.max(1, hunk.afterStart)}`;
	return hunk.section ? `§ ${hunk.section} · ${line}` : line;
}

/** Notes that the next message carries, in change order. */
export function reviewNotes(): {
	hunkId: string;
	index: number;
	text: string;
}[] {
	const { task, comments } = reviewStore.getState();
	if (!task) return [];
	return task.hunks.flatMap((hunk, index) => {
		const text = comments[hunk.id]?.trim();
		return text ? [{ hunkId: hunk.id, index: index + 1, text }] : [];
	});
}

/** The notes block appended to a review turn's prompt, or "" without notes. */
export function reviewNotesPrompt(): string {
	const task = reviewStore.getState().task;
	const notes = reviewNotes();
	if (!task || !notes.length) return "";
	const byId = new Map(task.hunks.map((hunk) => [hunk.id, hunk]));
	return [
		`Review notes on your changes in round ${task.round}. Revise those changes accordingly and keep the others as they are:`,
		...notes.map((note) => {
			const hunk = byId.get(note.hunkId);
			const where = hunk ? reviewHunkPlace(hunk) : "";
			const verdict = hunk?.decision === "rejected" ? ", rejected" : "";
			return `- Change ${note.index} (${where}${verdict}): ${note.text}`;
		}),
	].join("\n");
}

/** Errors of the last work-copy build, as project-relative lines. */
function workBuildErrors(task: ReviewSnapshot): string[] {
	const snap =
		texBuildStore.getState().byRoot[normalizePath(task.workRoot)] ?? null;
	const prefix = `${normalizePath(task.workDir)}/`;
	const relative = (path: string) => {
		const normalized = normalizePath(path);
		return normalized.startsWith(prefix)
			? normalized.slice(prefix.length)
			: normalized.split("/").pop() || normalized;
	};
	const errors =
		snap?.diagnostics
			.filter((item) => item.severity === "error")
			.slice(0, 20)
			.map(
				(item) => `- ${relative(item.path)}:${item.line}: ${item.message}`,
			) ?? [];
	return errors.length ? errors : ["- (see the LaTeX log)"];
}

/** Put a fix request for the failed work-copy build into the composer. */
export function draftReviewFix(): void {
	const task = reviewStore.getState().task;
	if (!task) return;
	setPendingAgentComposerPrompt(
		[
			"The working copy no longer compiles. Fix these LaTeX errors without changing anything else:",
			...workBuildErrors(task),
		].join("\n"),
	);
	presentAgentComposer();
}
