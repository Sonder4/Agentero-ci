/**
 * Folder an Agent conversation runs in (its ACP session cwd). A conversation
 * keeps the folder it started in (`ChatSessionHistoryItem.workingDir`); unset
 * means the Vault root. A new conversation uses, in order: the folder picked
 * in the composer, the paper's folder when it becomes a writing task, then
 * the Vault root.
 */

import type { AgentSessionStore } from "@/lib/agent/agent-session-store";
import type { AcpSessionInfo } from "@/lib/agent/api";
import { readJsonStorage, writeJsonStorage } from "@/lib/core/storage";
import { isRemoteVaultHandle } from "@/lib/vault/remote/remote-vault";
import { writingTaskWorkingDir } from "@/lib/writing/tasks";

/** A pending choice belongs to one surface and one Vault. */
export function newConversationWorkingDir(
	vault: string | null,
	draft: AgentSessionStore["draftWorkingDir"],
	useWritingProject = true,
): string | null {
	if (!vault) return null;
	return (
		(draft?.vault === vault ? draft.path : null) ??
		(useWritingProject ? writingTaskWorkingDir(vault) : null)
	);
}

const HISTORY_KEY = "agentero.agent.working-folders.v1";

function historyKey(vault: string, agentId: string) {
	return `${HISTORY_KEY}:${JSON.stringify([vault, agentId])}`;
}

export function rememberWorkingDirectory(
	vault: string | null,
	agentId: string,
	row: AcpSessionInfo,
): void {
	if (!vault || isRemoteVaultHandle(vault) || !row.cwd) return;
	const key = historyKey(vault, agentId);
	const previous = readJsonStorage<AcpSessionInfo[]>(key, []);
	writeJsonStorage(
		key,
		[row, ...previous.filter((item) => item.sessionId !== row.sessionId)].slice(
			0,
			100,
		),
	);
}

export function mergeWorkingDirectoryHistory(
	vault: string | null,
	agentId: string,
	listed: AcpSessionInfo[],
): AcpSessionInfo[] {
	if (!vault || isRemoteVaultHandle(vault)) return listed;
	// Provider listings are scoped to the Vault root and can omit a session
	// launched in a folder elsewhere. Only restore ids recorded by this Vault.
	const saved = readJsonStorage<AcpSessionInfo[]>(
		historyKey(vault, agentId),
		[],
	);
	const dirs = new Map(saved.map((item) => [item.sessionId, item.cwd]));
	const ids = new Set(listed.map((item) => item.sessionId));
	return [
		...listed.map((item) => ({
			...item,
			cwd: dirs.get(item.sessionId) ?? item.cwd,
		})),
		...saved.filter((item) => !ids.has(item.sessionId)),
	];
}
