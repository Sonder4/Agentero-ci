import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { useTauriEvent } from "@/hooks/use-tauri-event";
import {
	commands,
	events,
	type ManagedMcpServer,
	type McpLibraryAction,
} from "@/lib/core/bindings";
import { callApi } from "@/lib/core/ipc";
import { notifyError, notifySuccess } from "@/lib/core/notify";
import { type McpStatus, mcpGetStatus, mcpSetEnabled } from "@/lib/mcp/status";
import type { AppSettings } from "@/lib/settings";

type Credential = { id: string; name: string; value: string };
type Form = {
	name: string;
	enabled: boolean;
	type: "stdio" | "http";
	target: string;
	args: string;
	credentials: Credential[];
};

const empty: Form = {
	name: "",
	enabled: true,
	type: "stdio",
	target: "",
	args: "",
	credentials: [],
};

function fromServer(server: ManagedMcpServer): Form {
	const transport = server.transport;
	const stdio = transport.type === "stdio";
	return {
		name: server.name,
		enabled: server.enabled,
		type: transport.type,
		target: stdio ? transport.command : transport.url,
		args: stdio ? transport.args.join("\n") : "",
		credentials: Object.entries(stdio ? transport.env : transport.headers).map(
			([name, value]) => ({ id: crypto.randomUUID(), name, value }),
		),
	};
}

export function McpManagementPane({
	settings,
	patch,
	vaultPath,
}: {
	settings: AppSettings;
	patch: (partial: Partial<AppSettings>) => void;
	vaultPath?: string | null;
}) {
	const { t } = useTranslation(["settings", "common"]);
	const [servers, setServers] = useState<ManagedMcpServer[]>([]);
	const [status, setStatus] = useState<McpStatus | null>(null);
	const [form, setForm] = useState<Form>(empty);
	const [editing, setEditing] = useState(false);
	const [removing, setRemoving] = useState<string | null>(null);
	const [target, setTarget] = useState<string | null>(null);
	const [busy, setBusy] = useState(false);

	const onError = useCallback(
		(error: unknown) =>
			notifyError(t("mcpManagement.failed"), { description: String(error) }),
		[t],
	);
	const refresh = useCallback(async () => {
		try {
			setServers(await callApi(() => commands.managedMcpList()));
		} catch (error) {
			onError(error);
		}
	}, [onError]);

	useEffect(() => {
		void refresh();
		void mcpGetStatus().then(setStatus).catch(onError);
	}, [refresh, onError]);
	useTauriEvent(events.mcpStatus, setStatus);

	const run = async (fn: () => Promise<void>) => {
		setBusy(true);
		try {
			await fn();
		} catch (error) {
			onError(error);
		} finally {
			setBusy(false);
		}
	};

	const change = (action: McpLibraryAction, done?: () => void) =>
		run(async () => {
			try {
				await callApi(() => commands.managedMcpChange(action));
				done?.();
			} finally {
				await refresh();
			}
		});

	const submit = () => {
		const names = form.credentials.map((row) => row.name.trim());
		if (
			names.some((name) => !name) ||
			new Set(names.map((name) => name.toUpperCase())).size !== names.length
		) {
			notifyError(t("mcpManagement.invalidFields"));
			return;
		}
		const credentials = Object.fromEntries(
			form.credentials.map((row, index) => [names[index], row.value]),
		);
		const transport: ManagedMcpServer["transport"] =
			form.type === "stdio"
				? {
						type: "stdio",
						command: form.target.trim(),
						args: form.args === "" ? [] : form.args.split(/\r?\n/),
						env: credentials,
					}
				: { type: "http", url: form.target.trim(), headers: credentials };
		void change(
			{
				kind: "save",
				server: { name: form.name.trim(), enabled: form.enabled, transport },
			},
			() => {
				setForm(empty);
				setEditing(false);
			},
		);
	};

	const project = target ?? vaultPath ?? "";
	const updateField = (id: string, patch: Partial<Credential>) => {
		setForm((current) => ({
			...current,
			credentials: current.credentials.map((row) =>
				row.id === id ? { ...row, ...patch } : row,
			),
		}));
	};

	return (
		<div className="max-w-3xl space-y-6 text-sm">
			<h2 className="text-lg font-semibold">{t("nav.mcp")}</h2>
			<div className="divide-y rounded-lg border">
				<div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2.5">
					<div>
						<p className="font-medium">{t("mcpManagement.loopback")}</p>
						<p className="text-xs text-muted-foreground">
							{status?.url ?? t("mcpManagement.builtin")}
						</p>
					</div>
					<Button
						type="button"
						size="sm"
						variant="outline"
						disabled={busy || !status}
						data-ui-action="settings.mcp.builtin.toggle"
						onClick={() =>
							void run(async () => {
								const enabled = !(status?.enabled ?? settings.mcpEnabled);
								const next = await mcpSetEnabled(enabled);
								setStatus(next);
								patch({ mcpEnabled: next.enabled });
								if (enabled && next.lastError) throw new Error(next.lastError);
							})
						}
					>
						{t(
							status?.enabled
								? "mcpManagement.disable"
								: "mcpManagement.enable",
						)}
					</Button>
				</div>
				{servers.map((server) => {
					const id = `settings.mcp.server.${server.name}`;
					return (
						<div key={id} className="space-y-2 px-3 py-2.5">
							<div className="flex flex-wrap items-center justify-between gap-2">
								<div>
									<p className="font-medium">{server.name}</p>
									<p className="text-xs text-muted-foreground">
										{server.transport.type === "stdio" ? "stdio" : "HTTP"}
									</p>
								</div>
								<div className="flex flex-wrap gap-1">
									<Button
										size="sm"
										variant="outline"
										disabled={busy}
										data-ui-action={`${id}.toggle`}
										onClick={() =>
											void change({
												kind: "save",
												server: { ...server, enabled: !server.enabled },
											})
										}
									>
										{t(
											server.enabled
												? "mcpManagement.disable"
												: "mcpManagement.enable",
										)}
									</Button>
									<Button
										size="sm"
										variant="ghost"
										disabled={busy}
										data-ui-action={`${id}.edit`}
										onClick={() => {
											setForm(fromServer(server));
											setEditing(true);
											setRemoving(null);
										}}
									>
										{t("mcpManagement.edit")}
									</Button>
									<Button
										size="sm"
										variant="ghost"
										disabled={busy}
										data-ui-action={`${id}.remove`}
										onClick={() => setRemoving(server.name)}
									>
										{t("mcpManagement.remove")}
									</Button>
								</div>
							</div>
							{removing === server.name && (
								<div className="space-y-2">
									<p>
										{t("mcpManagement.confirmRemove", { name: server.name })}
									</p>
									<div className="flex gap-2">
										<Button
											variant="destructive"
											size="sm"
											disabled={busy}
											data-ui-action={`${id}.confirm`}
											onClick={() =>
												void change(
													{ kind: "remove", name: server.name },
													() => {
														setRemoving(null);
														if (form.name === server.name) {
															setForm(empty);
															setEditing(false);
														}
													},
												)
											}
										>
											{t("mcpManagement.remove")}
										</Button>
										<Button
											variant="ghost"
											size="sm"
											data-ui-action={`${id}.cancel`}
											onClick={() => setRemoving(null)}
										>
											{t("common:cancel")}
										</Button>
									</div>
								</div>
							)}
						</div>
					);
				})}
			</div>
			<form
				className="space-y-2"
				onSubmit={(event) => {
					event.preventDefault();
					void submit();
				}}
			>
				<h3 className="font-medium">
					{t(editing ? "mcpManagement.edit" : "mcpManagement.add")}
				</h3>
				<Input
					aria-label={t("mcpManagement.name")}
					placeholder={t("mcpManagement.name")}
					maxLength={23}
					disabled={editing || busy}
					value={form.name}
					data-ui-action="settings.mcp.form.name"
					onChange={(event) => setForm({ ...form, name: event.target.value })}
				/>
				<div className="flex gap-2">
					{(["stdio", "http"] as const).map((type) => (
						<Button
							key={type}
							type="button"
							size="sm"
							variant={form.type === type ? "default" : "outline"}
							aria-pressed={form.type === type}
							data-ui-action={`settings.mcp.form.transport.${type}`}
							onClick={() => {
								if (form.type !== type)
									setForm({
										...form,
										type,
										target: "",
										args: "",
										credentials: [],
									});
							}}
						>
							{type === "stdio" ? "stdio" : "HTTP"}
						</Button>
					))}
				</div>
				<Input
					aria-label={t(
						form.type === "stdio"
							? "mcpManagement.command"
							: "mcpManagement.url",
					)}
					placeholder={t(
						form.type === "stdio"
							? "mcpManagement.command"
							: "mcpManagement.url",
					)}
					data-ui-action={
						form.type === "stdio"
							? "settings.mcp.form.command"
							: "settings.mcp.form.url"
					}
					value={form.target}
					onChange={(event) => setForm({ ...form, target: event.target.value })}
				/>
				{form.type === "stdio" && (
					<Textarea
						aria-label={t("mcpManagement.args")}
						placeholder={t("mcpManagement.args")}
						data-ui-action="settings.mcp.form.args"
						value={form.args}
						onChange={(event) => setForm({ ...form, args: event.target.value })}
					/>
				)}
				{form.credentials.map((row, index) => (
					<div key={row.id} className="flex flex-wrap gap-2">
						<Input
							className="min-w-28 flex-1"
							aria-label={t(
								form.type === "stdio"
									? "mcpManagement.envName"
									: "mcpManagement.headerName",
							)}
							placeholder={t(
								form.type === "stdio"
									? "mcpManagement.envName"
									: "mcpManagement.headerName",
							)}
							data-ui-action={`settings.mcp.form.field.${index}.name`}
							value={row.name}
							onChange={(event) =>
								updateField(row.id, { name: event.target.value })
							}
						/>
						<Input
							className="min-w-28 flex-1"
							aria-label={t("mcpManagement.secret")}
							placeholder={t("mcpManagement.secret")}
							type="password"
							autoComplete="off"
							data-ui-action={`settings.mcp.form.field.${index}.value`}
							value={row.value}
							onChange={(event) =>
								updateField(row.id, { value: event.target.value })
							}
						/>
						<Button
							type="button"
							variant="ghost"
							size="sm"
							data-ui-action={`settings.mcp.form.field.${index}.remove`}
							onClick={() =>
								setForm({
									...form,
									credentials: form.credentials.filter(
										(field) => field.id !== row.id,
									),
								})
							}
						>
							{t("mcpManagement.remove")}
						</Button>
					</div>
				))}
				<div className="flex flex-wrap gap-2">
					<Button
						type="button"
						size="sm"
						variant="outline"
						data-ui-action="settings.mcp.form.field.add"
						onClick={() =>
							setForm({
								...form,
								credentials: [
									...form.credentials,
									{ id: crypto.randomUUID(), name: "", value: "" },
								],
							})
						}
					>
						{t(
							form.type === "stdio"
								? "mcpManagement.addEnv"
								: "mcpManagement.addHeader",
						)}
					</Button>
					<Button
						type="submit"
						size="sm"
						disabled={busy || !form.name.trim() || !form.target.trim()}
						data-ui-action="settings.mcp.form.save"
					>
						{t("mcpManagement.save")}
					</Button>
					{editing && (
						<Button
							type="button"
							variant="ghost"
							size="sm"
							data-ui-action="settings.mcp.form.cancel"
							onClick={() => {
								setForm(empty);
								setEditing(false);
							}}
						>
							{t("common:cancel")}
						</Button>
					)}
				</div>
			</form>
			<form
				className="space-y-2"
				onSubmit={(event) => {
					event.preventDefault();
					void run(async () => {
						await callApi(() => commands.managedMcpSync(project));
						notifySuccess(t("mcpManagement.synced"));
					});
				}}
			>
				<h3 className="font-medium">{t("mcpManagement.sync")}</h3>
				<Input
					aria-label={t("skills.project")}
					placeholder={t("skills.project")}
					data-ui-action="settings.mcp.sync.project"
					value={project}
					onChange={(event) => setTarget(event.target.value)}
				/>
				<Button
					type="submit"
					size="sm"
					disabled={busy || !project.trim()}
					data-ui-action="settings.mcp.sync.submit"
				>
					{t("mcpManagement.sync")}
				</Button>
			</form>
		</div>
	);
}
