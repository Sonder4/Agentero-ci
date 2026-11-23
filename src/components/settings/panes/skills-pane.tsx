import { FolderOpen } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import {
	commands,
	type ManagedSkill,
	type SkillConflict,
	type SkillLibraryAction,
} from "@/lib/core/bindings";
import { callApi } from "@/lib/core/ipc";
import { notifyError, notifySuccess } from "@/lib/core/notify";
import { syncManagedSkills } from "@/lib/vault/managed-skills";

export function SkillsPane({ vaultPath }: { vaultPath?: string | null }) {
	const { t } = useTranslation(["settings", "common"]);
	const [skills, setSkills] = useState<ManagedSkill[]>([]);
	const [busy, setBusy] = useState(false);
	const [name, setName] = useState("");
	const [description, setDescription] = useState("");
	const [source, setSource] = useState("");
	const [target, setTarget] = useState<string | null>(null);
	const [editing, setEditing] = useState<{
		name: string;
		content: string;
	} | null>(null);
	const [deleting, setDeleting] = useState<string | null>(null);
	const [local, setLocal] = useState<{
		path: string;
		items: SkillConflict[];
	} | null>(null);
	const [replacing, setReplacing] = useState<string | null>(null);

	const refresh = useCallback(async () => {
		try {
			setSkills(await callApi(() => commands.managedSkillsList()));
		} catch (error) {
			notifyError(t("skills.failed"), { description: String(error) });
		}
	}, [t]);

	useEffect(() => {
		void refresh();
	}, [refresh]);

	const readConflicts = useCallback(
		(path: string) => callApi(() => commands.managedSkillsConflicts(path)),
		[],
	);
	useEffect(() => {
		if (!vaultPath) return;
		let current = true;
		void readConflicts(vaultPath)
			.then((items) => {
				if (current) setLocal({ path: vaultPath, items });
			})
			.catch((error) => {
				if (current)
					notifyError(t("skills.failed"), { description: String(error) });
			});
		return () => {
			current = false;
		};
	}, [readConflicts, t, vaultPath]);

	const perform = async (action: SkillLibraryAction, done?: () => void) => {
		setBusy(true);
		try {
			await callApi(() => commands.managedSkillsChange(action));
			done?.();
		} catch (error) {
			notifyError(t("skills.failed"), { description: String(error) });
		} finally {
			if (action.kind !== "open") await refresh();
			setBusy(false);
		}
	};

	const project = target ?? vaultPath ?? "";
	const sync = async () => {
		setBusy(true);
		try {
			await syncManagedSkills(project);
			setLocal({ path: project, items: await readConflicts(project) });
			setReplacing(null);
			notifySuccess(t("skills.synced"));
		} catch (error) {
			notifyError(t("skills.failed"), { description: String(error) });
		} finally {
			setBusy(false);
		}
	};

	const replace = async (path: string, conflict: SkillConflict) => {
		setBusy(true);
		setReplacing(null);
		try {
			const backup = await callApi(() =>
				commands.managedSkillsReplace(path, conflict),
			);
			notifySuccess(t("skills.backedUp"), { description: backup });
			setLocal({ path, items: await readConflicts(path) });
		} catch (error) {
			notifyError(t("skills.failed"), { description: String(error) });
		} finally {
			setBusy(false);
		}
	};

	return (
		<div className="max-w-3xl space-y-6 text-sm">
			<h2 className="text-lg font-semibold">{t("nav.skills")}</h2>
			{local &&
				local.path === (target ?? vaultPath) &&
				local.items.map((item) => {
					const key = `${item.placement.startsWith(".claude") ? "claude" : "shared"}.${item.name}`;
					return (
						<div key={key} className="space-y-2 rounded-lg border px-3 py-2.5">
							<p>{t("skills.localOverride", { name: item.name })}</p>
							<p className="break-all text-xs text-muted-foreground">
								{item.placement}/{item.name}
							</p>
							{replacing === key ? (
								<div className="space-y-2">
									<p>{t("skills.confirmReplace")}</p>
									<Button
										disabled={busy}
										size="sm"
										data-ui-action={`settings.skills.local.${key}.confirm`}
										onClick={() => void replace(local.path, item)}
									>
										{t("skills.replace")}
									</Button>
									<Button
										variant="ghost"
										size="sm"
										data-ui-action={`settings.skills.local.${key}.cancel`}
										onClick={() => setReplacing(null)}
									>
										{t("common:cancel")}
									</Button>
								</div>
							) : (
								<Button
									disabled={busy}
									variant="outline"
									size="sm"
									data-ui-action={`settings.skills.local.${key}.replace`}
									onClick={() => setReplacing(key)}
								>
									{t("skills.replace")}
								</Button>
							)}
						</div>
					);
				})}
			<div className="divide-y rounded-lg border">
				{skills.map((skill) => {
					const id = `settings.skills.${skill.builtin ? "builtin" : "mine"}.${skill.name}`;
					const shadowed =
						skill.builtin &&
						skills.some((item) => item.name === skill.name && !item.builtin);
					return (
						<div key={id} className="space-y-2 px-3 py-2.5">
							<div className="flex flex-wrap items-start justify-between gap-2">
								<div className="min-w-0 flex-1 break-words">
									<p className="font-medium">{skill.name}</p>
									<p className="text-xs text-muted-foreground">
										{t(skill.builtin ? "skills.builtin" : "skills.mine")}
										{shadowed ? ` · ${t("skills.shadowed")}` : null}
										{skill.overridesBuiltin
											? ` · ${t("skills.overrides")}`
											: null}
									</p>
								</div>
								<div className="flex flex-wrap items-center gap-1">
									{!shadowed && (
										<Button
											type="button"
											variant="outline"
											size="sm"
											data-ui-action={`${id}.toggle`}
											disabled={busy}
											onClick={() =>
												void perform({
													kind: skill.enabled ? "disable" : "enable",
													name: skill.name,
												})
											}
										>
											{t(skill.enabled ? "skills.disable" : "skills.enable")}
										</Button>
									)}
									<Button
										type="button"
										variant="ghost"
										size="icon-sm"
										aria-label={t("skills.openFolder")}
										data-ui-action={`${id}.open`}
										disabled={busy}
										onClick={() =>
											void perform({
												kind: "open",
												name: skill.name,
												builtin: skill.builtin,
											})
										}
									>
										<FolderOpen aria-hidden />
									</Button>
									{skill.content !== null && (
										<>
											<Button
												type="button"
												size="sm"
												variant="ghost"
												data-ui-action={`${id}.edit`}
												disabled={busy}
												onClick={() => {
													setDeleting(null);
													setEditing({
														name: skill.name,
														content: skill.content ?? "",
													});
												}}
											>
												{t("skills.edit")}
											</Button>
											<Button
												type="button"
												size="sm"
												variant="ghost"
												data-ui-action={`${id}.delete`}
												disabled={busy}
												onClick={() => {
													setEditing(null);
													setDeleting(skill.name);
												}}
											>
												{t("skills.delete")}
											</Button>
										</>
									)}
								</div>
							</div>
							<p className="break-words text-muted-foreground">
								{skill.description}
							</p>
							{!skill.builtin && editing?.name === skill.name && (
								<div className="space-y-2">
									<Textarea
										className="min-h-36 font-mono"
										aria-label={t("skills.contents")}
										data-ui-action="settings.skills.edit.content"
										value={editing.content}
										onChange={(event) =>
											setEditing({ ...editing, content: event.target.value })
										}
									/>
									<div className="flex gap-2">
										<Button
											type="button"
											size="sm"
											disabled={busy}
											data-ui-action="settings.skills.edit.save"
											onClick={() =>
												void perform({ kind: "edit", ...editing }, () =>
													setEditing(null),
												)
											}
										>
											{t("skills.save")}
										</Button>
										<Button
											type="button"
											size="sm"
											variant="ghost"
											data-ui-action="settings.skills.edit.cancel"
											onClick={() => setEditing(null)}
										>
											{t("common:cancel")}
										</Button>
									</div>
								</div>
							)}
							{!skill.builtin && deleting === skill.name && (
								<div className="space-y-2">
									<p>{t("skills.confirmDelete", { name: skill.name })}</p>
									<div className="flex gap-2">
										<Button
											type="button"
											size="sm"
											variant="destructive"
											disabled={busy}
											data-ui-action="settings.skills.delete.confirm"
											onClick={() =>
												void perform({ kind: "delete", name: skill.name }, () =>
													setDeleting(null),
												)
											}
										>
											{t("skills.delete")}
										</Button>
										<Button
											type="button"
											size="sm"
											variant="ghost"
											data-ui-action="settings.skills.delete.cancel"
											onClick={() => setDeleting(null)}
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
					void perform(
						{ kind: "create", name: name.trim(), description },
						() => {
							setName("");
							setDescription("");
						},
					);
				}}
			>
				<h3 className="font-medium">{t("skills.create")}</h3>
				<Input
					aria-label={t("skills.name")}
					placeholder={t("skills.name")}
					data-ui-action="settings.skills.create.name"
					maxLength={64}
					value={name}
					onChange={(event) => setName(event.target.value)}
				/>
				<Textarea
					aria-label={t("skills.description")}
					placeholder={t("skills.description")}
					data-ui-action="settings.skills.create.description"
					maxLength={1024}
					value={description}
					onChange={(event) => setDescription(event.target.value)}
				/>
				<Button
					type="submit"
					size="sm"
					disabled={busy || !name.trim() || !description.trim()}
					data-ui-action="settings.skills.create.submit"
				>
					{t("skills.create")}
				</Button>
			</form>
			<form
				className="space-y-2"
				onSubmit={(event) => {
					event.preventDefault();
					void perform({ kind: "add", source }, () => setSource(""));
				}}
			>
				<h3 className="font-medium">{t("skills.add")}</h3>
				<Input
					aria-label={t("skills.source")}
					placeholder={t("skills.source")}
					data-ui-action="settings.skills.add.source"
					value={source}
					onChange={(event) => setSource(event.target.value)}
				/>
				<Button
					type="submit"
					size="sm"
					disabled={busy || !source.trim()}
					data-ui-action="settings.skills.add.submit"
				>
					{t("skills.add")}
				</Button>
			</form>
			<form
				className="space-y-2"
				onSubmit={(event) => {
					event.preventDefault();
					void sync();
				}}
			>
				<h3 className="font-medium">{t("skills.sync")}</h3>
				<Input
					aria-label={t("skills.project")}
					placeholder={t("skills.project")}
					data-ui-action="settings.skills.sync.project"
					value={project}
					onChange={(event) => setTarget(event.target.value)}
				/>
				<Button
					type="submit"
					size="sm"
					disabled={busy || !project.trim()}
					data-ui-action="settings.skills.sync.submit"
				>
					{t("skills.sync")}
				</Button>
			</form>
		</div>
	);
}
