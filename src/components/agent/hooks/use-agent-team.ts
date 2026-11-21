import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
	commands,
	events,
	type TeamAction,
	type TeamSnapshot,
} from "@/lib/core/bindings";
import { errorText } from "@/lib/core/error";
import { callApi } from "@/lib/core/ipc";
import { notifyError } from "@/lib/core/notify";
import { isTauri } from "@/lib/core/tauri";
import { listenEventSafe } from "@/lib/core/tauri-events";

export function useAgentTeam(
	vaultPath: string | null,
	leadSession: string,
	/** Durable ACP id of the Lead; history items are addressed by it. */
	leadProviderId: string | null,
	blocked: boolean,
) {
	const { t } = useTranslation("agent");
	const [scope, setScope] = useState<{
		vault: string;
		snapshot: TeamSnapshot;
	} | null>(null);
	const team = scope?.vault === vaultPath ? scope.snapshot : null;
	const [workerId, setWorkerId] = useState<string | null>(null);
	const pending = useRef(false);
	const consumedRevision = useRef<number | null>(null);
	const sendReportsRef = useRef<((text: string) => Promise<boolean>) | null>(
		null,
	);
	const teamRef = useRef(team);
	teamRef.current = team;
	const vaultRef = useRef(vaultPath);
	vaultRef.current = vaultPath;
	const blockedRef = useRef(blocked);
	blockedRef.current = blocked;

	const storeSnapshot = useCallback((vault: string, snapshot: TeamSnapshot) => {
		if (vaultRef.current !== vault) return;
		setScope((current) =>
			current?.snapshot.id === snapshot.id &&
			current.snapshot.revision > snapshot.revision
				? current
				: { vault, snapshot },
		);
	}, []);

	const open = useCallback(
		async (requestedId: string) => {
			if (!vaultPath || !isTauri()) return null;
			const snapshot = await callApi(() =>
				commands.agentTeamOpen(vaultPath, requestedId),
			);
			storeSnapshot(vaultPath, snapshot);
			return snapshot;
		},
		[storeSnapshot, vaultPath],
	);

	const act = async (action: TeamAction) => {
		if (!vaultPath) return null;
		try {
			const current = teamRef.current ?? (await open(crypto.randomUUID()));
			if (!current || vaultRef.current !== vaultPath) return null;
			const next = await callApi(() =>
				commands.agentTeamAction(current.id, action),
			);
			storeSnapshot(vaultPath, next);
			return next;
		} catch (error) {
			notifyError(errorText(error));
			return null;
		}
	};

	/** Open an empty team so the Lead gets the team tools on its next turn. */
	const enable = async () => {
		if (teamRef.current) return teamRef.current;
		try {
			return await open(crypto.randomUUID());
		} catch (error) {
			notifyError(errorText(error));
			return null;
		}
	};

	useEffect(
		() =>
			listenEventSafe(events.agentTeamChanged, (snapshot) => {
				if (!vaultPath || snapshot.id !== teamRef.current?.id) return;
				storeSnapshot(vaultPath, snapshot);
			}),
		[storeSnapshot, vaultPath],
	);

	// Save under both ids: a new chat only has its local id at first, while a
	// conversation reopened from history is found by its provider id.
	useEffect(() => {
		if (!team || !vaultPath) return;
		try {
			for (const id of [leadSession, leadProviderId]) {
				if (id && id !== "draft")
					localStorage.setItem(keyFor(vaultPath, id), team.id);
			}
		} catch {
			/* browser storage unavailable */
		}
	}, [leadProviderId, leadSession, team, vaultPath]);

	/**
	 * Drop the shown team and reopen the one saved for this Lead session,
	 * looked up by any of its ids (provider id first).
	 */
	const reopen = useCallback(
		(ids: readonly (string | null | undefined)[]) => {
			setWorkerId(null);
			teamRef.current = null;
			setScope(null);
			consumedRevision.current = null;
			if (!vaultPath) return;
			try {
				for (const id of ids) {
					if (!id || id === "draft") continue;
					const saved = localStorage.getItem(keyFor(vaultPath, id));
					if (!saved) continue;
					void open(saved).catch((error) => notifyError(errorText(error)));
					return;
				}
			} catch {
				/* browser storage unavailable */
			}
		},
		[open, vaultPath],
	);
	const selectLeadSession = reopen;

	// Leaving a Vault releases its Host team. Coming back must reopen it,
	// not show the snapshot taken before the release.
	const leadIdsRef = useRef([leadProviderId, leadSession]);
	leadIdsRef.current = [leadProviderId, leadSession];
	const shownVault = useRef(vaultPath);
	useEffect(() => {
		if (shownVault.current === vaultPath) return;
		shownVault.current = vaultPath;
		reopen(leadIdsRef.current);
	}, [reopen, vaultPath]);

	useEffect(() => {
		const submit = sendReportsRef.current;
		if (blocked) {
			consumedRevision.current = null;
			return;
		}
		if (
			!team?.awaitingDelivery ||
			pending.current ||
			!submit ||
			consumedRevision.current === team.revision
		)
			return;
		pending.current = true;
		consumedRevision.current = team.revision;
		void (async () => {
			try {
				const batch = await callApi(() =>
					commands.agentTeamClaimReports(team.id),
				);
				if (!batch) return;
				let accepted = false;
				try {
					const stillCurrent =
						teamRef.current?.id === team.id && !blockedRef.current;
					if (stillCurrent) {
						const parts = batch.reports.map((report) => {
							const worker = team.workers.find(
								(worker) => worker.id === report.workerId,
							);
							const label = worker
								? t(`team.roles.${worker.config.role}`)
								: t("team.worker");
							return `## ${label}\n${report.text}`;
						});
						accepted = await submit(
							`${t("team.reportIntro")}\n\n${parts.join("\n\n")}`,
						);
					}
				} finally {
					await callApi(() =>
						commands.agentTeamFinishReports(team.id, batch.id, accepted),
					);
				}
			} catch (error) {
				notifyError(errorText(error));
			} finally {
				pending.current = false;
			}
		})();
	}, [blocked, t, team]);

	const worker =
		team?.workers.find(
			(worker) => worker.id === workerId && !worker.archived,
		) ?? null;
	return {
		team,
		worker,
		setWorkerId,
		selectLeadSession,
		act,
		enable,
		sendReportsRef,
	};
}

function keyFor(vault: string, session: string) {
	return `agentero-team::${vault}::${session}`;
}
