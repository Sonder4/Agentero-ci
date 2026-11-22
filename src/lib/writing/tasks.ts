/**
 * Writing tasks: Agent conversations that belong to one writing project, as
 * in Papilot's task list. The transcript stays in the Agent session history;
 * this module only records which project a conversation belongs to and the
 * user's name, pin and archive choices for it (per Vault, in localStorage).
 *
 * A conversation becomes a task when it starts from "New task", or when it
 * starts in the writing workspace while a project is open. It then runs in
 * the paper's folder unless the user picked another one.
 */

import { createStore } from "zustand/vanilla";
import {
	type AgentSessionRecord,
	agentSessionStore,
} from "@/lib/agent/agent-session-store";
import { readJsonStorage, writeJsonStorage } from "@/lib/core/storage";
import { getWorkspaceMode } from "@/lib/workspace/mode";

const STORAGE_KEY = "agentero.writingTasks.v1";
/** Archived writing projects (manifest project ids), per Vault. */
const ARCHIVE_KEY = "agentero.writingArchivedProjects.v1";

export type WritingTask = {
	projectId: string;
	/** Session row ids and provider session ids seen for this conversation. */
	keys: string[];
	createdAt: number;
	title?: string;
	pinnedAt?: number;
	archived?: boolean;
};

type WritingTaskState = {
	vault: string | null;
	tasks: WritingTask[];
	/** Project shown in the writing sidebar. */
	currentProjectId: string | null;
	/** Folder of the current project. */
	currentProjectDir: string | null;
	/** Project for the conversation started from "New task". */
	pendingProjectId: string | null;
	pendingProjectDir: string | null;
	/** Projects hidden from the paper list; their files stay where they are. */
	archivedProjectIds: string[];
};

export const writingTaskStore = createStore<WritingTaskState>(() => ({
	vault: null,
	tasks: [],
	currentProjectId: null,
	currentProjectDir: null,
	pendingProjectId: null,
	pendingProjectDir: null,
	archivedProjectIds: [],
}));

type Saved = Record<string, WritingTask[]>;

function save(tasks: WritingTask[]): void {
	const { vault } = writingTaskStore.getState();
	writingTaskStore.setState({ tasks });
	if (!vault) return;
	const all = readJsonStorage<Saved>(STORAGE_KEY, {});
	writeJsonStorage(STORAGE_KEY, { ...all, [vault]: tasks });
}

export function bindWritingTasks(vault: string | null): void {
	if (writingTaskStore.getState().vault === vault) return;
	const saved = vault ? readJsonStorage<Saved>(STORAGE_KEY, {})[vault] : [];
	const archived = vault
		? readJsonStorage<Record<string, string[]>>(ARCHIVE_KEY, {})[vault]
		: [];
	writingTaskStore.setState({
		vault,
		tasks: Array.isArray(saved) ? saved : [],
		currentProjectId: null,
		currentProjectDir: null,
		pendingProjectId: null,
		pendingProjectDir: null,
		archivedProjectIds: Array.isArray(archived) ? archived : [],
	});
}

export function setWritingProjectArchived(
	projectId: string,
	archived: boolean,
): void {
	const { vault, archivedProjectIds } = writingTaskStore.getState();
	const next = archived
		? [...new Set([...archivedProjectIds, projectId])]
		: archivedProjectIds.filter((id) => id !== projectId);
	writingTaskStore.setState({ archivedProjectIds: next });
	if (!vault) return;
	const all = readJsonStorage<Record<string, string[]>>(ARCHIVE_KEY, {});
	writeJsonStorage(ARCHIVE_KEY, { ...all, [vault]: next });
}

export function setCurrentWritingProject(
	vault: string,
	projectId: string | null,
	directory: string | null,
): void {
	bindWritingTasks(vault);
	const state = writingTaskStore.getState();
	if (
		state.currentProjectId !== projectId ||
		state.currentProjectDir !== directory
	)
		writingTaskStore.setState({
			currentProjectId: projectId,
			currentProjectDir: directory,
		});
}

/**
 * Folder for the next conversation if it becomes a task: the paper's own
 * folder. Null when it will not be a task.
 */
export function writingTaskWorkingDir(vault: string): string | null {
	const state = writingTaskStore.getState();
	if (state.vault !== vault) return null;
	return (
		state.pendingProjectDir ??
		(getWorkspaceMode() === "writing" ? state.currentProjectDir : null)
	);
}

/** The next conversation that starts belongs to `projectId`. */
export function markNextWritingTask(
	projectId: string,
	directory: string,
): void {
	writingTaskStore.setState({
		pendingProjectId: projectId,
		pendingProjectDir: directory,
	});
}

function sessionKeys(session: AgentSessionRecord): string[] {
	const provider = session.providerSessionId?.trim();
	return provider && provider !== session.id
		? [session.id, provider]
		: [session.id];
}

/** Make an existing conversation a task of `projectId`. */
export function addSessionToWritingTasks(
	projectId: string,
	session: AgentSessionRecord,
): void {
	const { tasks } = writingTaskStore.getState();
	if (taskForSession(tasks, session)) return;
	save([
		...tasks,
		{ projectId, keys: sessionKeys(session), createdAt: Date.now() },
	]);
}

export function taskForSession(
	tasks: readonly WritingTask[],
	session: AgentSessionRecord,
): WritingTask | undefined {
	const keys = sessionKeys(session);
	return tasks.find((task) => keys.some((key) => task.keys.includes(key)));
}

function patchTask(target: WritingTask, patch: Partial<WritingTask>): void {
	save(
		writingTaskStore
			.getState()
			.tasks.map((task) => (task === target ? { ...task, ...patch } : task)),
	);
}

export function renameWritingTask(task: WritingTask, title: string): void {
	const next = title.trim();
	patchTask(task, { title: next || undefined });
}

export function toggleWritingTaskPin(task: WritingTask): void {
	patchTask(task, { pinnedAt: task.pinnedAt ? undefined : Date.now() });
}

export function setWritingTaskArchived(
	task: WritingTask,
	archived: boolean,
): void {
	patchTask(task, { archived: archived || undefined, pinnedAt: undefined });
}

export function removeWritingTask(target: WritingTask): void {
	save(writingTaskStore.getState().tasks.filter((task) => task !== target));
}

export function archiveProjectTasks(projectId: string): void {
	save(
		writingTaskStore
			.getState()
			.tasks.map((task) =>
				task.projectId === projectId
					? { ...task, archived: true, pinnedAt: undefined }
					: task,
			),
	);
}

let watching = false;

/** Tag new conversations and follow their changing runtime ids. Idempotent. */
export function watchWritingTaskSessions(): void {
	if (watching) return;
	watching = true;
	agentSessionStore.subscribe((state, previous) => {
		const { tasks, pendingProjectId, currentProjectId } =
			writingTaskStore.getState();
		let next = tasks;
		let changed = false;
		const started =
			previous.activeTabId === "draft" && state.activeTabId !== "draft";
		const projectId =
			pendingProjectId ??
			(getWorkspaceMode() === "writing" ? currentProjectId : null);
		// The send pipeline activates the new runtime id before it inserts the
		// history row, so tag the id itself; the provider id joins below once
		// the row carries it.
		const startedId = state.activeTabId;
		if (
			started &&
			projectId &&
			!next.some((task) => task.keys.includes(startedId))
		) {
			const row = state.sessions.find((item) => item.id === startedId);
			next = [
				...next,
				{
					projectId,
					keys: row ? sessionKeys(row) : [startedId],
					createdAt: Date.now(),
				},
			];
			changed = true;
		}
		if (started && pendingProjectId)
			writingTaskStore.setState({
				pendingProjectId: null,
				pendingProjectDir: null,
			});
		if (state.sessions !== previous.sessions) {
			next = next.map((task) => {
				const row = state.sessions.find((candidate) =>
					sessionKeys(candidate).some((key) => task.keys.includes(key)),
				);
				const missing = row
					? sessionKeys(row).filter((key) => !task.keys.includes(key))
					: [];
				if (!missing.length) return task;
				changed = true;
				// Every turn gets a new runtime id; the provider id keeps matching.
				return { ...task, keys: [...task.keys, ...missing].slice(-8) };
			});
		}
		if (changed) save(next);
	});
}
