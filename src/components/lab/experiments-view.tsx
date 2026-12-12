/**
 * Research Lab board: machines (pure SSH compute targets), campaigns, runs.
 *
 * Same `agentero_core::features::lab` store the headless CLI uses, so a
 * campaign created here is immediately visible to `agentero campaign list` and
 * the results table lives in `experiments/<id>/results.table.json`.
 */

import { listen } from "@tauri-apps/api/event";
import {
	Loader2,
	Play,
	Plus,
	RefreshCw,
	Server,
	Square,
	ThumbsDown,
	ThumbsUp,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useVaultStore } from "@/hooks/use-app-stores";
import {
	type CampaignRecord,
	commands,
	type LabCampaignDetail,
	type MachineConfig,
	type MachineProbe,
	type RunRecord,
} from "@/lib/core/bindings";
import { errorText } from "@/lib/core/error";
import { notifyError } from "@/lib/core/notify";

const STATUS_TONE: Record<string, string> = {
	proposed: "bg-muted text-muted-foreground",
	queued: "bg-amber-500/15 text-amber-700 dark:text-amber-400",
	running: "bg-sky-500/15 text-sky-700 dark:text-sky-400",
	succeeded: "bg-emerald-500/15 text-emerald-700 dark:text-emerald-400",
	failed: "bg-destructive/15 text-destructive",
	cancelled: "bg-muted text-muted-foreground",
};

type ApiEnvelope<T> = {
	ok: boolean;
	data: T | null;
	error: { code: string; message: string; details?: unknown } | null;
};

/**
 * Unwrap one command call: the typed IPC envelope (`ok | error`) around the
 * core `ApiResult` body the Rust handlers return.
 */
async function call<T>(
	fn: () => Promise<
		{ status: "ok"; data: ApiEnvelope<T> } | { status: "error"; error: string }
	>,
): Promise<T> {
	const result = await fn();
	if (result.status === "error") throw new Error(result.error);
	const body = result.data;
	if (!body.ok) throw new Error(body.error?.message ?? "operation failed");
	return body.data as T;
}

function formatMetric(value: number): string {
	if (!Number.isFinite(value)) return "-";
	if (Number.isInteger(value)) return String(value);
	return value.toFixed(3).replace(/0+$/, "").replace(/\.$/, "");
}

export function ExperimentsView({ active }: { active: boolean }) {
	const { t } = useTranslation("app");
	const vaultPath = useVaultStore((state) => state.vaultPath);
	const [campaigns, setCampaigns] = useState<CampaignRecord[]>([]);
	const [machines, setMachines] = useState<MachineConfig[]>([]);
	const [probes, setProbes] = useState<MachineProbe[]>([]);
	const [selectedId, setSelectedId] = useState<string | null>(null);
	const [detail, setDetail] = useState<LabCampaignDetail | null>(null);
	const [busy, setBusy] = useState<string | null>(null);
	const [error, setError] = useState<string | null>(null);
	const [creating, setCreating] = useState(false);
	const [title, setTitle] = useState("");
	const [metric, setMetric] = useState("");
	const [machine, setMachine] = useState("local");
	const [runTitle, setRunTitle] = useState("");
	const [runCommand, setRunCommand] = useState("");
	const [openRunId, setOpenRunId] = useState<string | null>(null);
	const [logText, setLogText] = useState<string | null>(null);

	const vault = vaultPath ?? "";

	const fail = useCallback((cause: unknown) => {
		const message = errorText(cause);
		setError(message);
		notifyError(message);
	}, []);

	const loadCampaigns = useCallback(async () => {
		if (!vault) return;
		try {
			const [next, list] = await Promise.all([
				call(() => commands.labCampaignsList(vault)),
				call(() => commands.labMachinesList(vault)),
			]);
			setCampaigns(next);
			setMachines(list);
			setSelectedId((current) => current ?? next[0]?.id ?? null);
		} catch (cause) {
			fail(cause);
		}
	}, [vault, fail]);

	const loadDetail = useCallback(
		async (campaignId: string) => {
			if (!vault) return;
			try {
				setDetail(await call(() => commands.labCampaignGet(vault, campaignId)));
			} catch (cause) {
				fail(cause);
			}
		},
		[vault, fail],
	);

	useEffect(() => {
		if (!vault) return;
		void loadCampaigns();
		void call(() => commands.labStartPolling(vault)).catch(() => undefined);
		return () => {
			setCampaigns([]);
			setDetail(null);
			setSelectedId(null);
		};
	}, [vault, loadCampaigns]);

	useEffect(() => {
		if (selectedId) void loadDetail(selectedId);
		else setDetail(null);
	}, [selectedId, loadDetail]);

	// The Host poller streams run updates while a campaign is running.
	useEffect(() => {
		let stop: (() => void) | undefined;
		void listen<{ vault: string; run: RunRecord }>(
			"lab:run-updated",
			(event) => {
				if (!selectedId || event.payload.run.campaignId !== selectedId) return;
				void loadDetail(selectedId);
				void loadCampaigns();
			},
		).then((unlisten) => {
			stop = unlisten;
		});
		return () => stop?.();
	}, [selectedId, loadDetail, loadCampaigns]);

	const probeAll = useCallback(async () => {
		if (!vault) return;
		setBusy("probe");
		try {
			const probe = await call(() => commands.labMachineProbe(vault, ""));
			setProbes([probe]);
		} catch (cause) {
			fail(cause);
		} finally {
			setBusy(null);
		}
	}, [vault, fail]);

	const createCampaign = useCallback(async () => {
		if (!vault || !title.trim()) return;
		setBusy("create");
		try {
			const created = await call(() =>
				commands.labCampaignCreate({
					vault,
					id: null,
					title: title.trim(),
					goal: null,
					kind: "ml",
					autonomy: "copilot",
					metricName: metric.trim() || null,
					metricDirection: "higher",
					metricBaseline: null,
					metricTarget: null,
					defaultMachine: machine,
					allowedMachines: [machine],
					repoPath: null,
					baseBranch: null,
					envCmd: null,
					linkedPapers: [],
					linkedNotes: [],
					maxRuns: null,
					maxDurationMins: null,
					locale: navigator.language,
				}),
			);
			setTitle("");
			setMetric("");
			setCreating(false);
			await loadCampaigns();
			setSelectedId(created.id);
		} catch (cause) {
			fail(cause);
		} finally {
			setBusy(null);
		}
	}, [vault, title, metric, machine, loadCampaigns, fail]);

	const startRun = useCallback(async () => {
		if (!vault || !selectedId || !detail) return;
		setBusy("run");
		try {
			if (runTitle.trim() || runCommand.trim()) {
				const proposed = await call(() =>
					commands.labRunPropose({
						vault,
						campaignId: selectedId,
						title:
							runTitle.trim() ||
							t("lab.run.defaultTitle", { defaultValue: "New run" }),
						hypothesis: null,
						machineId: detail.campaign.defaultMachine ?? machine,
						workdir: null,
						command: runCommand.trim() || null,
						gpus: 0,
						useWorktree: true,
						params: {},
					}),
				);
				await call(() =>
					commands.labRunStart({
						vault,
						campaignId: selectedId,
						runId: proposed.id,
					}),
				);
				setRunTitle("");
				setRunCommand("");
			} else {
				const proposed = detail.runs.find((run) => run.status === "proposed");
				if (!proposed) return;
				await call(() =>
					commands.labRunStart({
						vault,
						campaignId: selectedId,
						runId: proposed.id,
					}),
				);
			}
			await loadDetail(selectedId);
		} catch (cause) {
			fail(cause);
		} finally {
			setBusy(null);
		}
	}, [
		vault,
		selectedId,
		detail,
		runTitle,
		runCommand,
		machine,
		loadDetail,
		fail,
		t,
	]);

	const cancelRun = useCallback(
		async (run: RunRecord) => {
			if (!vault || !selectedId) return;
			setBusy(run.id);
			try {
				await call(() =>
					commands.labRunCancel({
						vault,
						campaignId: selectedId,
						runId: run.id,
					}),
				);
				await loadDetail(selectedId);
			} catch (cause) {
				fail(cause);
			} finally {
				setBusy(null);
			}
		},
		[vault, selectedId, loadDetail, fail],
	);

	const decideRun = useCallback(
		async (run: RunRecord, decision: "keep" | "discard") => {
			if (!vault || !selectedId) return;
			setBusy(run.id);
			try {
				await call(() =>
					commands.labRunDecide({
						vault,
						campaignId: selectedId,
						runId: run.id,
						decision,
						summary: null,
					}),
				);
				await loadDetail(selectedId);
			} catch (cause) {
				fail(cause);
			} finally {
				setBusy(null);
			}
		},
		[vault, selectedId, loadDetail, fail],
	);

	const showLogs = useCallback(
		async (run: RunRecord) => {
			if (!vault || !selectedId) return;
			setOpenRunId(run.id);
			setLogText(null);
			try {
				const text = await call(() =>
					commands.labRunLogs({
						vault,
						campaignId: selectedId,
						runId: run.id,
						lines: 200,
					}),
				);
				setLogText(text);
			} catch (cause) {
				setLogText(errorText(cause));
			}
		},
		[vault, selectedId],
	);

	const machineLabel = useMemo(() => {
		const map = new Map(
			machines.map((entry) => [entry.id, entry.label ?? entry.id]),
		);
		for (const probe of probes) {
			if (probe.error) continue;
			const parts: string[] = [];
			const gpus = probe.gpus ?? [];
			if (gpus.length > 0) parts.push(`${gpus.length} GPU`);
			if (probe.cpus) parts.push(`${probe.cpus}C`);
			if (parts.length > 0)
				map.set(
					probe.machineId,
					`${map.get(probe.machineId) ?? probe.machineId} · ${parts.join(" ")}`,
				);
		}
		return map;
	}, [machines, probes]);

	if (!vault) {
		return (
			<div className="flex h-full items-center justify-center text-sm text-muted-foreground">
				{t("lab.needVault", { defaultValue: "先打开一个知识库" })}
			</div>
		);
	}

	return (
		<div className="flex h-full min-h-0 w-full flex-col overflow-hidden bg-background">
			<header className="flex shrink-0 items-center gap-2 border-b px-3 py-2">
				<span className="text-sm font-medium">
					{t("lab.title", { defaultValue: "实验" })}
				</span>
				<Button
					size="sm"
					variant="ghost"
					className="h-7 gap-1.5 px-2 text-xs"
					data-ui-action="lab.machine.probe"
					disabled={busy === "probe"}
					onClick={() => void probeAll()}
				>
					{busy === "probe" ? (
						<Loader2 className="size-3.5 animate-spin" />
					) : (
						<Server className="size-3.5" />
					)}
					{t("lab.machine.probe", { defaultValue: "检测服务器" })}
				</Button>
				<div className="flex-1" />
				<Button
					size="sm"
					variant="outline"
					className="h-7 gap-1.5 px-2 text-xs"
					data-ui-action="lab.campaign.create.open"
					onClick={() => setCreating((value) => !value)}
				>
					<Plus className="size-3.5" />
					{t("lab.campaign.create", { defaultValue: "新建实验" })}
				</Button>
			</header>

			{creating ? (
				<div className="flex shrink-0 flex-wrap items-center gap-2 border-b bg-muted/30 px-3 py-2">
					<Input
						className="h-8 w-56 text-xs"
						placeholder={t("lab.campaign.titlePlaceholder", {
							defaultValue: "实验名称",
						})}
						value={title}
						data-ui-action="lab.campaign.title"
						onChange={(event) => setTitle(event.target.value)}
					/>
					<Input
						className="h-8 w-40 text-xs"
						placeholder={t("lab.campaign.metricPlaceholder", {
							defaultValue: "主指标，如 val_acc",
						})}
						value={metric}
						data-ui-action="lab.campaign.metric"
						onChange={(event) => setMetric(event.target.value)}
					/>
					<select
						className="h-8 rounded-md border bg-background px-2 text-xs"
						value={machine}
						data-ui-action="lab.campaign.machine"
						onChange={(event) => setMachine(event.target.value)}
					>
						{machines.map((entry) => (
							<option key={entry.id} value={entry.id}>
								{machineLabel.get(entry.id) ?? entry.id}
							</option>
						))}
					</select>
					<Button
						size="sm"
						className="h-8 text-xs"
						data-ui-action="lab.campaign.submit"
						disabled={!title.trim() || busy === "create"}
						onClick={() => void createCampaign()}
					>
						{t("lab.campaign.submit", { defaultValue: "创建" })}
					</Button>
				</div>
			) : null}

			{error ? (
				<div className="shrink-0 border-b border-destructive/40 bg-destructive/5 px-3 py-1.5 text-xs text-destructive">
					{error}
				</div>
			) : null}

			<div className="flex min-h-0 flex-1 overflow-hidden">
				<aside className="w-64 shrink-0 overflow-y-auto border-r">
					{campaigns.length === 0 ? (
						<p className="p-3 text-xs text-muted-foreground">
							{t("lab.campaign.empty", {
								defaultValue: "还没有实验。用「新建实验」创建第一个。",
							})}
						</p>
					) : null}
					{campaigns.map((campaign) => {
						const selected = campaign.id === selectedId;
						return (
							<button
								key={campaign.id}
								type="button"
								data-ui-action={`lab.campaign.select.${campaign.id}`}
								className={`flex w-full flex-col gap-0.5 border-b px-3 py-2 text-left text-xs hover:bg-muted/50 ${
									selected ? "bg-muted/70" : ""
								}`}
								onClick={() => setSelectedId(campaign.id)}
							>
								<span className="truncate font-medium">{campaign.title}</span>
								<span className="truncate text-muted-foreground">
									{[
										campaign.primaryMetric?.name,
										campaign.defaultMachine,
										campaign.autonomy,
									]
										.filter(Boolean)
										.join(" · ")}
								</span>
							</button>
						);
					})}
				</aside>

				<section className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden">
					{detail ? (
						<>
							<div className="flex shrink-0 flex-wrap items-center gap-2 border-b px-3 py-2 text-xs">
								<span className="font-medium">{detail.campaign.title}</span>
								{detail.campaign.primaryMetric ? (
									<Badge variant="secondary" className="text-[10px]">
										{detail.campaign.primaryMetric.name} ·{" "}
										{detail.campaign.primaryMetric.direction === "lower"
											? t("lab.metric.lower", { defaultValue: "越小越好" })
											: t("lab.metric.higher", { defaultValue: "越大越好" })}
									</Badge>
								) : null}
								<Badge variant="outline" className="text-[10px]">
									{detail.campaign.autonomy}
								</Badge>
								<div className="flex-1" />
								<Button
									size="sm"
									variant="ghost"
									className="h-7 px-2 text-xs"
									data-ui-action="lab.campaign.refresh"
									onClick={() => void loadDetail(detail.campaign.id)}
								>
									<RefreshCw className="size-3.5" />
								</Button>
							</div>

							<div className="flex shrink-0 flex-wrap items-center gap-2 border-b bg-muted/20 px-3 py-2">
								<Input
									className="h-8 w-48 text-xs"
									placeholder={t("lab.run.titlePlaceholder", {
										defaultValue: "运行标题",
									})}
									value={runTitle}
									data-ui-action="lab.run.title"
									onChange={(event) => setRunTitle(event.target.value)}
								/>
								<Input
									className="h-8 min-w-64 flex-1 text-xs font-mono"
									placeholder={t("lab.run.commandPlaceholder", {
										defaultValue: "命令，如 python train.py --lr 3e-4",
									})}
									value={runCommand}
									data-ui-action="lab.run.command"
									onChange={(event) => setRunCommand(event.target.value)}
								/>
								<Button
									size="sm"
									className="h-8 gap-1.5 text-xs"
									data-ui-action="lab.run.start"
									disabled={busy === "run"}
									onClick={() => void startRun()}
								>
									<Play className="size-3.5" />
									{t("lab.run.start", { defaultValue: "启动运行" })}
								</Button>
							</div>

							<div className="min-h-0 flex-1 overflow-auto">
								<table className="w-full text-left text-xs">
									<thead className="sticky top-0 bg-background/95 text-muted-foreground">
										<tr>
											<th className="px-3 py-1.5 font-medium">Run</th>
											<th className="px-2 py-1.5 font-medium">
												{t("lab.run.status", { defaultValue: "状态" })}
											</th>
											<th className="px-2 py-1.5 font-medium">
												{t("lab.run.metric", { defaultValue: "指标" })}
											</th>
											<th className="px-2 py-1.5 font-medium">
												{t("lab.run.machine", { defaultValue: "服务器" })}
											</th>
											<th className="px-2 py-1.5 font-medium">
												{t("lab.run.actions", { defaultValue: "操作" })}
											</th>
										</tr>
									</thead>
									<tbody>
										{detail.runs.map((run) => (
											<tr key={run.id} className="border-t align-top">
												<td className="px-3 py-1.5">
													<button
														type="button"
														className="text-left font-medium hover:underline"
														data-ui-action={`lab.run.open.${run.id}`}
														onClick={() => void showLogs(run)}
													>
														{run.title}
													</button>
													<div className="text-[10px] text-muted-foreground">
														{run.id}
													</div>
												</td>
												<td className="px-2 py-1.5">
													<span
														className={`rounded px-1.5 py-0.5 text-[10px] ${STATUS_TONE[run.status] ?? ""}`}
													>
														{run.status}
													</span>
												</td>
												<td className="px-2 py-1.5 font-mono text-[11px]">
													{Object.entries(run.latestMetrics ?? {})
														.slice(0, 2)
														.map(
															([name, value]) =>
																`${name}=${formatMetric(Number(value))}`,
														)
														.join(" ") || "-"}
												</td>
												<td className="px-2 py-1.5 text-[11px] text-muted-foreground">
													{machineLabel.get(run.machineId) ?? run.machineId}
												</td>
												<td className="px-2 py-1.5">
													<div className="flex items-center gap-1">
														{run.status === "running" ||
														run.status === "queued" ? (
															<Button
																size="sm"
																variant="ghost"
																className="h-6 px-1.5"
																data-ui-action={`lab.run.cancel.${run.id}`}
																disabled={busy === run.id}
																onClick={() => void cancelRun(run)}
															>
																<Square className="size-3" />
															</Button>
														) : null}
														{run.status === "succeeded" ||
														run.status === "failed" ? (
															<>
																<Button
																	size="sm"
																	variant="ghost"
																	className="h-6 px-1.5"
																	data-ui-action={`lab.run.keep.${run.id}`}
																	disabled={busy === run.id}
																	onClick={() => void decideRun(run, "keep")}
																>
																	<ThumbsUp className="size-3" />
																</Button>
																<Button
																	size="sm"
																	variant="ghost"
																	className="h-6 px-1.5"
																	data-ui-action={`lab.run.discard.${run.id}`}
																	disabled={busy === run.id}
																	onClick={() => void decideRun(run, "discard")}
																>
																	<ThumbsDown className="size-3" />
																</Button>
															</>
														) : null}
													</div>
												</td>
											</tr>
										))}
									</tbody>
								</table>
								{detail.runs.length === 0 ? (
									<p className="p-3 text-xs text-muted-foreground">
										{t("lab.run.empty", {
											defaultValue: "还没有运行。填命令后点「启动运行」。",
										})}
									</p>
								) : null}
							</div>

							{openRunId ? (
								<div className="max-h-56 shrink-0 overflow-auto border-t bg-muted/30 p-2">
									<div className="mb-1 flex items-center gap-2 text-[10px] text-muted-foreground">
										<span className="font-medium">{openRunId}</span>
										<span>{detail.studyNoteRel}</span>
									</div>
									<pre className="whitespace-pre-wrap break-words font-mono text-[11px] leading-relaxed">
										{logText ??
											t("lab.run.loadingLogs", { defaultValue: "读取日志…" })}
									</pre>
								</div>
							) : null}
						</>
					) : (
						<div className="flex flex-1 items-center justify-center text-xs text-muted-foreground">
							{active
								? t("lab.campaign.pick", {
										defaultValue: "选择一个实验查看运行",
									})
								: null}
						</div>
					)}
				</section>
			</div>
		</div>
	);
}
