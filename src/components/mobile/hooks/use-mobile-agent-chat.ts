import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
	appendAssistantLine,
	appendStreamChunk,
	appendUserLine,
	completeStream,
} from "@/components/mobile/chat-lines";
import type {
	AcpLoadSessionResult,
	AgentFailedEvent,
	AgentLine,
	AgentPermissionRequest,
	AgentResultEvent,
	AgentStatusEvent,
	AgentStreamEvent,
	AgentTurnPhase,
} from "@/components/mobile/types";
import { bridgeRpc, listenBridgeEvent } from "@/lib/bridge/client";
import { bridgeErrorMessage } from "@/lib/bridge/errors";
import {
	forgetOperationId,
	forgetOperationIds,
	hasKeptOperation,
	keptOperationNotes,
	outcomeUnknownMessage,
	withOperationId,
} from "@/lib/bridge/operations";
import { toSafeDisposer } from "@/lib/core/tauri-events";

/**
 * Key prefix of the `agent_run_once` operation ids kept for one session of
 * one agent. The session is part of it: the same short prompt sent from
 * another session is a new run, not a retry of the one whose outcome was
 * unknown.
 */
function agentRunKey(agentId: string | null, sessionId: string | null): string {
	return `agent_run_once:${agentId ?? ""}:${sessionId ?? "new"}:`;
}

/** User lines in `lines` whose text is `prompt`. */
function countUserLines(
	lines: readonly { kind?: string; role?: string; text: string }[],
	prompt: string,
): number {
	return lines.filter(
		(line) =>
			(line.kind ?? line.role) === "user" && line.text.trim() === prompt,
	).length;
}

/**
 * What an `agent_run_once` attempt whose outcome is unknown keeps next to its
 * operation id: the prompt, and how many user lines with it the timeline had
 * before the send. A history with more of them shows the run reached the
 * desktop. Kept with the id (see `withOperationId`), so a remount of the page
 * still finds it.
 */
type RunNote = { prompt: string; before: number };

function isRunNote(note: unknown): note is RunNote {
	return (
		typeof note === "object" &&
		note !== null &&
		typeof (note as RunNote).prompt === "string" &&
		typeof (note as RunNote).before === "number"
	);
}

/**
 * Chat state machine for the mobile agent page: subscribes to the bridged
 * agent events of the current session, restores the timeline on launch and
 * when returning to the foreground, and submits new prompts.
 */
export function useMobileAgentChat({
	agentId,
	sessionId,
	onSessionId,
}: {
	agentId: string | null;
	sessionId: string | null;
	onSessionId: (sessionId: string | null) => void;
}) {
	const { t } = useTranslation("mobile");
	const [lines, setLines] = useState<AgentLine[]>([]);
	const [sending, setSending] = useState(false);
	const [restoring, setRestoring] = useState(false);
	const [permission, setPermission] = useState<AgentPermissionRequest | null>(
		null,
	);
	/** Loading phase of the in-flight turn (label under the sending state). */
	const [phase, setPhase] = useState<AgentStatusEvent | null>(null);
	const sessionRef = useRef<string | null>(sessionId);
	const pendingPermissionRef = useRef<AgentPermissionRequest | null>(null);
	pendingPermissionRef.current = permission;
	const linesRef = useRef(lines);
	linesRef.current = lines;

	const restore = useCallback(
		async (target: string) => {
			setRestoring(true);
			try {
				const history = await bridgeRpc<AcpLoadSessionResult>(
					"agent_load_session",
					{
						agentId: agentId ?? undefined,
						sessionId: target,
					},
				);
				// A run the history shows reached the desktop: sending its prompt
				// again is a new run. A run it does not show keeps its id: an
				// automatic restore (launch, return to the foreground) may come
				// before the desktop recorded it.
				const sessions = [
					agentRunKey(agentId, target),
					agentRunKey(agentId, history.sessionId),
				];
				for (const prefix of sessions) {
					for (const [key, note] of keptOperationNotes(prefix)) {
						if (
							isRunNote(note) &&
							countUserLines(history.lines, note.prompt) > note.before
						) {
							forgetOperationId(key);
						}
					}
				}
				sessionRef.current = history.sessionId;
				onSessionId(history.sessionId);
				setLines(
					history.lines.map((line) => ({
						id: line.id,
						role: line.kind === "user" ? "user" : "assistant",
						text: line.text,
					})),
				);
			} catch {
				// Session history is best-effort; keep the current timeline.
			} finally {
				setRestoring(false);
			}
		},
		[agentId, onSessionId],
	);

	useEffect(() => {
		if (sessionRef.current) void restore(sessionRef.current);
	}, [restore]);

	useEffect(() => {
		const onVisible = () => {
			if (document.visibilityState !== "visible") return;
			if (sessionRef.current) void restore(sessionRef.current);
		};
		document.addEventListener("visibilitychange", onVisible);
		return () => document.removeEventListener("visibilitychange", onVisible);
	}, [restore]);

	useEffect(() => {
		let active = true;
		const unlisten = [
			toSafeDisposer(
				listenBridgeEvent<AgentStreamEvent>("agent:stream", (event) => {
					if (!active || event.sessionId !== sessionRef.current) return;
					setPhase(null);
					setLines((current) => appendStreamChunk(current, event.chunk));
				}),
			),
			toSafeDisposer(
				listenBridgeEvent<AgentStatusEvent>("agent:status", (event) => {
					if (!active || event.sessionId !== sessionRef.current) return;
					if (
						event.phase !== "starting" &&
						event.phase !== "waiting-model" &&
						event.phase !== "reconnecting"
					) {
						return;
					}
					setPhase({ ...event, phase: event.phase as AgentTurnPhase });
				}),
			),
			toSafeDisposer(
				listenBridgeEvent<AgentResultEvent>("agent:completed", (event) => {
					if (!active || event.sessionId !== sessionRef.current) return;
					setSending(false);
					setPhase(null);
					setLines((current) => completeStream(current, event.content));
				}),
			),
			toSafeDisposer(
				listenBridgeEvent<AgentFailedEvent>("agent:failed", (event) => {
					if (!active || event.sessionId !== sessionRef.current) return;
					setSending(false);
					setPhase(null);
					setLines((current) =>
						appendAssistantLine(current, event.error || t("agent.failed")),
					);
				}),
			),
			toSafeDisposer(
				listenBridgeEvent<AgentPermissionRequest>(
					"agent:permission-request",
					(event) => {
						if (!active || event.sessionId !== sessionRef.current) return;
						setPermission(event);
					},
				),
			),
		];
		return () => {
			active = false;
			for (const off of unlisten) off();
			const pending = pendingPermissionRef.current;
			if (pending) {
				void bridgeRpc("agent_respond_permission", {
					requestId: pending.requestId,
					optionId: null,
				});
			}
		};
	}, [t]);

	const clearSession = useCallback(() => {
		const current = sessionRef.current;
		// A new conversation is a new run, even for a prompt an earlier new
		// conversation sent whose outcome was unknown.
		const fresh = agentRunKey(agentId, null);
		forgetOperationIds(fresh);
		sessionRef.current = null;
		setLines([]);
		setSending(false);
		setPhase(null);
		setPermission(null);
		onSessionId(null);
		if (current) {
			void bridgeRpc("agent_cancel_run", { sessionId: current }).catch(
				() => undefined,
			);
		}
	}, [agentId, onSessionId]);

	const respondToPermission = useCallback((optionId: string | null) => {
		const pending = pendingPermissionRef.current;
		if (!pending) return;
		setPermission(null);
		void bridgeRpc("agent_respond_permission", {
			requestId: pending.requestId,
			optionId,
		});
	}, []);

	const send = useCallback(
		async (value: string) => {
			const next = value.trim();
			if (!next || sending) return;
			const key = `${agentRunKey(agentId, sessionRef.current)}${next}`;
			const note: RunNote = {
				prompt: next,
				before: countUserLines(linesRef.current, next),
			};
			// A kept id: the desktop may answer with the earlier run's result
			// and send no event for it, so the timeline is read back below.
			const replay = hasKeptOperation(key);
			setLines((previous) => appendUserLine(previous, next));
			setSending(true);
			setPhase(null);
			try {
				// Resending the same prompt from the same session after a dropped
				// link reuses the operation id, so the desktop does not start a
				// second run.
				const accepted = await withOperationId(
					key,
					(operationId) =>
						bridgeRpc<{ sessionId: string }>("agent_run_once", {
							agentId: agentId ?? undefined,
							prompt: next,
							permissionMode: "ask",
							operationId,
						}),
					note,
				);
				sessionRef.current = accepted.sessionId;
				onSessionId(accepted.sessionId);
				if (replay) {
					// No event may follow a replayed answer: end the sending state
					// here and show the run as the desktop recorded it. A run that
					// only starts now still streams into the restored timeline.
					setSending(false);
					setPhase(null);
					await restore(accepted.sessionId);
				}
			} catch (error) {
				setSending(false);
				setPhase(null);
				setLines((current) =>
					appendAssistantLine(
						current,
						outcomeUnknownMessage(error) ??
							bridgeErrorMessage(error) ??
							(error instanceof Error ? error.message : t("agent.failed")),
					),
				);
			}
		},
		[agentId, onSessionId, restore, sending, t],
	);

	return {
		lines,
		sending,
		restoring,
		permission,
		phase,
		restore,
		send,
		clearSession,
		respondToPermission,
	};
}
