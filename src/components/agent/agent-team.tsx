import { ChevronDown, Plus } from "lucide-react";
import { type FormEvent, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { ComposerPermission } from "@/components/agent/composer/composer-permission";
import type { useAgentTeam } from "@/components/agent/hooks/use-agent-team";
import {
	Message,
	MessageContent,
	MessageResponse,
} from "@/components/agent/message";
import { Button } from "@/components/ui/button";
import {
	Popover,
	PopoverContent,
	PopoverTrigger,
} from "@/components/ui/popover";
import {
	Select,
	SelectContent,
	SelectItem,
	SelectTrigger,
	SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import type { AgentOption } from "@/lib/agent/chat-state";
import {
	events,
	type TeamPermission,
	type TeamRole,
} from "@/lib/core/bindings";
import { listenEventSafe } from "@/lib/core/tauri-events";
import { cn } from "@/lib/core/utils";

type Controller = ReturnType<typeof useAgentTeam>;
const roles = [
	"literature",
	"analysis",
	"writing",
	"reviewer",
	"typesetting",
] satisfies TeamRole[];

export function AgentTeamRow({
	controller,
	agents,
	selectedAgentId,
	disabled,
}: {
	controller: Controller;
	agents: AgentOption[];
	selectedAgentId: string | null;
	disabled: boolean;
}) {
	const { t } = useTranslation("agent");
	const { team, worker, setWorkerId } = controller;
	const [open, setOpen] = useState(false);
	const [role, setRole] = useState<TeamRole>("literature");
	const [agentId, setAgentId] = useState("");
	const [permission, setPermission] = useState<TeamPermission>("readOnly");
	const [prompt, setPrompt] = useState("");
	const [submitting, setSubmitting] = useState(false);
	const available = agents.filter(
		(agent) => agent.id && agent.template !== "zhihu",
	);
	const choice = agentId || selectedAgentId || available[0]?.id || "";
	const create = async (event: FormEvent<HTMLFormElement>) => {
		event.preventDefault();
		if (!choice || submitting) return;
		setSubmitting(true);
		const result = await controller.act({
			action: "create",
			config: { role, agentId: choice, permission },
			prompt: prompt.trim() || null,
		});
		setSubmitting(false);
		if (result) {
			setPrompt("");
			setOpen(false);
		}
	};

	return (
		<nav
			aria-label={t("team.title")}
			className="flex min-h-7 shrink-0 items-center gap-1.5 overflow-x-auto whitespace-nowrap px-3 text-muted-foreground text-xs [scrollbar-width:none]"
		>
			<button
				type="button"
				data-ui-action="agent.team.session.lead"
				aria-pressed={!worker}
				data-agent-team-tab=""
				onClick={() => setWorkerId(null)}
				className="rounded px-1 hover:text-foreground aria-pressed:font-medium aria-pressed:text-foreground"
			>
				{t("team.lead")}
			</button>
			{team?.workers
				.filter((entry) => !entry.archived)
				.map((entry) => (
					<button
						key={entry.id}
						type="button"
						data-ui-action={`agent.team.session.${entry.id}`}
						aria-pressed={entry.id === worker?.id}
						data-agent-team-tab=""
						onClick={() => setWorkerId(entry.id)}
						className="rounded px-1 hover:text-foreground aria-pressed:font-medium aria-pressed:text-foreground"
					>
						<span aria-hidden className="mr-1 text-muted-foreground">
							·
						</span>
						{t(`team.roles.${entry.config.role}`)}
					</button>
				))}
			<Popover open={open} onOpenChange={setOpen}>
				<PopoverTrigger asChild>
					<Button
						type="button"
						variant="ghost"
						size="icon-xs"
						data-ui-action="agent.team.add"
						disabled={disabled || !available.length}
						aria-label={t("team.add")}
					>
						<Plus className="size-3" aria-hidden />
					</Button>
				</PopoverTrigger>
				<PopoverContent
					align="start"
					collisionPadding={8}
					aria-label={t("team.add")}
					className="w-[min(20rem,calc(100vw-16px))] rounded-xl p-3"
				>
					<form onSubmit={(event) => void create(event)} className="space-y-2">
						<Select
							value={role}
							onValueChange={(value) => {
								const chosen = roles.find((item) => item === value);
								if (chosen) setRole(chosen);
							}}
						>
							<SelectTrigger
								data-ui-action="agent.team.role"
								aria-label={t("team.role")}
								className="w-full"
							>
								<SelectValue />
							</SelectTrigger>
							<SelectContent position="popper">
								{roles.map((item) => (
									<SelectItem
										key={item}
										value={item}
										data-ui-action={`agent.team.role.${item}`}
									>
										{t(`team.roles.${item}`)}
									</SelectItem>
								))}
							</SelectContent>
						</Select>
						<Select value={choice} onValueChange={setAgentId}>
							<SelectTrigger
								data-ui-action="agent.team.agent"
								aria-label={t("agentMenu.title")}
								className="w-full"
							>
								<SelectValue />
							</SelectTrigger>
							<SelectContent position="popper">
								{available.map((agent) =>
									agent.id ? (
										<SelectItem
											key={agent.key}
											value={agent.id}
											data-ui-action={`agent.team.agent.${agent.id}`}
										>
											{agent.name}
										</SelectItem>
									) : null,
								)}
							</SelectContent>
						</Select>
						<Select
							value={permission}
							onValueChange={(value) =>
								setPermission(value === "ask" ? "ask" : "readOnly")
							}
						>
							<SelectTrigger
								data-ui-action="agent.team.permission"
								aria-label={t("team.permission")}
								className="w-full"
							>
								<SelectValue />
							</SelectTrigger>
							<SelectContent position="popper">
								<SelectItem
									value="readOnly"
									data-ui-action="agent.team.permission.readOnly"
								>
									{t("team.readOnly")}
								</SelectItem>
								<SelectItem
									value="ask"
									data-ui-action="agent.team.permission.ask"
								>
									{t("team.ask")}
								</SelectItem>
							</SelectContent>
						</Select>
						<Textarea
							rows={2}
							value={prompt}
							onChange={(event) => setPrompt(event.target.value)}
							aria-label={t("team.task")}
							placeholder={t("team.taskOptional")}
							data-ui-action="agent.team.task"
						/>
						<div className="flex items-center justify-between gap-2">
							{team ? (
								<span />
							) : (
								<Button
									type="button"
									size="sm"
									variant="ghost"
									className="px-1 text-muted-foreground"
									data-ui-action="agent.team.enable"
									onClick={() => {
										void controller.enable().then((result) => {
											if (result) setOpen(false);
										});
									}}
								>
									{t("team.enableLead")}
								</Button>
							)}
							<Button
								type="submit"
								size="sm"
								disabled={submitting || !choice}
								data-ui-action="agent.team.create"
							>
								{t("team.add")}
							</Button>
						</div>
					</form>
				</PopoverContent>
			</Popover>
		</nav>
	);
}

export function AgentTeamActivity({ controller }: { controller: Controller }) {
	const { t } = useTranslation("agent");
	const workers = controller.team?.workers ?? [];
	const reports = controller.team?.reports.slice(-3) ?? [];
	const dispatches = workers
		.flatMap((worker) =>
			worker.dispatches.map((dispatch) => ({
				worker,
				dispatch,
			})),
		)
		.filter(
			({ dispatch }) =>
				dispatch.status === "queued" || dispatch.status === "running",
		);
	if (!reports.length && !dispatches.length) return null;
	return (
		<div className="mx-auto w-full max-w-[35rem] px-3 text-muted-foreground text-xs">
			{dispatches.slice(-3).map(({ worker, dispatch }) => (
				<details key={dispatch.id}>
					<summary
						data-ui-action={`agent.team.receipt.${dispatch.id}`}
						className="cursor-pointer truncate py-1"
					>
						{t("team.dispatched", {
							name: t(`team.roles.${worker.config.role}`),
						})}{" "}
						· {t(`team.status.${dispatch.status}`)}
					</summary>
					<p className="whitespace-pre-wrap pl-2">{dispatch.prompt}</p>
				</details>
			))}
			{reports.map((report) => {
				const worker = workers.find((entry) => entry.id === report.workerId);
				if (!worker) return null;
				return (
					<details key={report.id}>
						<summary
							data-ui-action={`agent.team.report.${report.id}`}
							className="cursor-pointer truncate py-1"
						>
							{t("team.reported", {
								name: t(`team.roles.${worker.config.role}`),
							})}
						</summary>
						<div className="max-h-28 overflow-auto whitespace-pre-wrap pl-2">
							{report.text}
						</div>
						<Button
							type="button"
							size="sm"
							variant="ghost"
							data-ui-action={`agent.team.report.open.${report.id}`}
							onClick={() => controller.setWorkerId(worker.id)}
						>
							{t("team.openWorker")}
						</Button>
					</details>
				);
			})}
		</div>
	);
}

export function AgentWorkerView({ controller }: { controller: Controller }) {
	const { t } = useTranslation("agent");
	const { team, worker } = controller;
	const [text, setText] = useState("");
	const [stream, setStream] = useState({ id: "", text: "" });
	const [permission, setPermission] = useState<
		import("@/lib/agent").PermissionRequest | null
	>(null);
	const active = worker?.dispatches.find((entry) => entry.status === "running");
	useEffect(() => {
		if (!active?.id) return;
		const offStream = listenEventSafe(events.agentStream, (event) => {
			if (event.sessionId !== active.id || event.kind !== "message") return;
			setStream((current) => ({
				id: event.sessionId,
				text: (
					(current.id === event.sessionId ? current.text : "") + event.chunk
				).slice(-65536),
			}));
		});
		const offPermission = listenEventSafe(
			events.agentPermissionRequest,
			(event) => {
				if (event.sessionId === active.id) setPermission(event);
			},
		);
		return () => {
			offStream();
			offPermission();
		};
	}, [active?.id]);
	if (!team || !worker) return null;
	const dispatch = async (steer: boolean) => {
		if (!text.trim()) return;
		const result = await controller.act({
			action: "send",
			workerId: worker.id,
			prompt: text,
			steer,
		});
		if (result) setText("");
	};
	return (
		<div className="flex min-h-0 flex-1 flex-col">
			<div className="min-h-0 flex-1 overflow-auto p-4">
				<div className="mx-auto max-w-[35rem] space-y-3">
					{worker.dispatches.map((entry) => {
						const report = team.reports.find(
							(record) => record.dispatchId === entry.id,
						);
						const answer =
							report?.text ?? (entry.id === stream.id ? stream.text : "");
						return (
							<div key={entry.id} className="space-y-2">
								<Message from="user">
									<MessageContent className="whitespace-pre-wrap">
										{entry.prompt}
									</MessageContent>
								</Message>
								<div
									className={cn(
										"flex items-center gap-1.5 text-muted-foreground text-xs",
										entry.status === "failed" && "text-destructive",
									)}
								>
									{t(`team.status.${entry.status}`)}
									{entry.status === "queued" ? (
										<Button
											type="button"
											size="sm"
											variant="ghost"
											data-ui-action={`agent.team.cancel.${entry.id}`}
											onClick={() =>
												void controller.act({
													action: "cancelQueued",
													workerId: worker.id,
													dispatchId: entry.id,
												})
											}
										>
											{t("team.cancel")}
										</Button>
									) : null}
								</div>
								{answer ? (
									<Message from="assistant">
										<MessageContent>
											<MessageResponse>{answer}</MessageResponse>
										</MessageContent>
									</Message>
								) : null}
							</div>
						);
					})}
				</div>
			</div>
			<div className="mx-auto w-full max-w-[35rem] p-3">
				{permission && active && permission.sessionId === active.id ? (
					<ComposerPermission
						key={permission.requestId}
						request={permission}
						onDismiss={() => setPermission(null)}
					/>
				) : (
					<form
						className="rounded-xl border bg-background p-2"
						onSubmit={(event) => {
							event.preventDefault();
							void dispatch(false);
						}}
					>
						<Textarea
							className="min-h-12 border-0 bg-transparent shadow-none"
							rows={2}
							data-ui-action="agent.team.worker.input"
							aria-label={t("team.task")}
							placeholder={t("team.task")}
							value={text}
							onChange={(event) => setText(event.target.value)}
						/>
						<div className="flex flex-wrap justify-end gap-1">
							<Button
								type="button"
								size="sm"
								variant="ghost"
								data-ui-action={`agent.team.archive.${worker.id}`}
								onClick={() =>
									void controller.act({
										action: "archive",
										workerId: worker.id,
									})
								}
							>
								{t("team.archive")}
							</Button>
							{active ? (
								<Button
									type="button"
									size="sm"
									variant="ghost"
									data-ui-action={`agent.team.interrupt.${worker.id}`}
									onClick={() =>
										void controller.act({
											action: "interrupt",
											workerId: worker.id,
										})
									}
								>
									{t("team.interrupt")}
								</Button>
							) : null}
							{active ? (
								<Button
									type="button"
									size="sm"
									variant="ghost"
									data-ui-action={`agent.team.steer.${worker.id}`}
									disabled={!text.trim()}
									onClick={() => void dispatch(true)}
								>
									{t("team.steer")}
								</Button>
							) : null}
							<Button
								type="submit"
								size="sm"
								data-ui-action="agent.team.dispatch"
								disabled={!text.trim()}
							>
								{t("team.send")}
								<ChevronDown className="size-3 -rotate-90" aria-hidden />
							</Button>
						</div>
					</form>
				)}
			</div>
		</div>
	);
}
