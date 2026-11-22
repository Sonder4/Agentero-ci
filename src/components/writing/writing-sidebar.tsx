/**
 * Writing-mode left rail, modelled on Papilot: the paper switcher on top, the
 * open paper's manuscript, history and review below it, then the paper's
 * tasks (Agent conversations). Reading-only entries (Recycle Bin, Plaza, the
 * thesis shelf) stay in the reading rail.
 */

import {
	Archive,
	ArchiveRestore,
	Check,
	ChevronDown,
	ChevronRight,
	Ellipsis,
	FileText,
	GitCompare,
	History,
	Loader2,
	Pencil,
	Pin,
	PinOff,
	Plus,
	ScrollText,
	Search,
	Trash2,
} from "lucide-react";
import {
	type ReactNode,
	useEffect,
	useMemo,
	useState,
	useSyncExternalStore,
} from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import {
	deleteHistorySession,
	renameHistorySessionTitle,
} from "@/components/agent/hooks/use-agent-history";
import { TreeRowActionButton } from "@/components/sidebar/tree-row-action-button";
import {
	FILE_TREE_ROW_SELECTED_STATE,
	FILE_TREE_ROW_STATE,
} from "@/components/sidebar/tree-row-styles";
import { Button } from "@/components/ui/button";
import {
	Dialog,
	DialogContent,
	DialogDescription,
	DialogFooter,
	DialogHeader,
	DialogTitle,
} from "@/components/ui/dialog";
import {
	DropdownMenu,
	DropdownMenuContent,
	DropdownMenuItem,
	DropdownMenuLabel,
	DropdownMenuSeparator,
	DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import {
	Popover,
	PopoverContent,
	PopoverTrigger,
} from "@/components/ui/popover";
import { NewProjectButton } from "@/components/writing/new-project-button";
import { NewProjectForm } from "@/components/writing/new-project-form";
import { ProjectSettingsButton } from "@/components/writing/project-settings-button";
import {
	useVaultStore,
	useWorkspaceStore,
	useWritingStore,
} from "@/hooks/use-app-stores";
import i18n from "@/i18n";
import {
	type AgentSessionRecord,
	agentSessionStore,
} from "@/lib/agent/agent-session-store";
import {
	agentPanelRequestStore,
	requestAgentPanel,
} from "@/lib/agent/panel-requests";
import { errorText } from "@/lib/core/error";
import { logger } from "@/lib/core/logger";
import { notifyError } from "@/lib/core/notify";
import { normalizePath } from "@/lib/core/path";
import { readJsonStorage, writeJsonStorage } from "@/lib/core/storage";
import { cn } from "@/lib/core/utils";
import { openRightTabInRail, uiStore } from "@/lib/shell/ui-store";
import { type FileNode, joinVaultPath } from "@/lib/vault";
import { loadDirChildren } from "@/lib/vault/store";
import { openWritingFile } from "@/lib/workspace/navigation";
import {
	type ExplicitWritingProject,
	listExplicitWritingProjects,
} from "@/lib/writing/project-manifest";
import {
	reviewStore,
	setProjectView,
	startWritingReview,
} from "@/lib/writing/review";
import { closeWritingHistory, openWritingHistory } from "@/lib/writing/store";
import {
	addSessionToWritingTasks,
	archiveProjectTasks,
	bindWritingTasks,
	markNextWritingTask,
	removeWritingTask,
	renameWritingTask,
	setCurrentWritingProject,
	setWritingProjectArchived,
	setWritingTaskArchived,
	taskForSession,
	toggleWritingTaskPin,
	type WritingTask,
	watchWritingTaskSessions,
	writingTaskStore,
} from "@/lib/writing/tasks";
import { trashWritingProject } from "@/lib/writing/trash";
import { writingTreeStore } from "@/lib/writing/tree-target";

const ROW = cn(
	"flex h-7 w-full min-w-0 items-center gap-2 rounded-md px-2.5 text-left text-sm outline-none",
	FILE_TREE_ROW_STATE,
);

function pathKey(path: string): string {
	return normalizePath(path).toLowerCase();
}

function contains(directory: string, path: string): boolean {
	const dir = pathKey(directory);
	const target = pathKey(path);
	return target === dir || target.startsWith(`${dir}/`);
}

/** Writing projects in the Vault and the one the sidebar is showing. */
export function useWritingProjects(vaultPath: string): {
	projects: ExplicitWritingProject[];
	current: ExplicitWritingProject | null;
} {
	const tree = useVaultStore((s) => s.tree);
	const revision = useStore(writingTreeStore, (s) => s.revision);
	const [projectList, setProjectList] = useState<{
		vault: string;
		projects: ExplicitWritingProject[];
	} | null>(null);
	const projects = projectList?.vault === vaultPath ? projectList.projects : [];
	// biome-ignore lint/correctness/useExhaustiveDependencies: the tree and revision signal project folders changing on disk.
	useEffect(() => {
		let cancelled = false;
		void listExplicitWritingProjects(vaultPath).then(
			(list) => {
				if (!cancelled)
					setProjectList({
						vault: vaultPath,
						projects: [...list].sort((a, b) =>
							a.manifest.name.localeCompare(b.manifest.name),
						),
					});
			},
			(error: unknown) =>
				logger.warn("writing projects unavailable", {
					error: errorText(error),
				}),
		);
		return () => {
			cancelled = true;
		};
	}, [vaultPath, tree, revision]);
	const activeRoot = useWorkspaceStore(
		(s) => s.tabs.find((tab) => tab.id === s.activeTabId)?.writingRoot ?? null,
	);
	const chosenId = useStore(writingTaskStore, (s) => s.currentProjectId);
	const archivedIds = useStore(writingTaskStore, (s) => s.archivedProjectIds);
	const listed = projects.filter(
		(project) => !archivedIds.includes(project.manifest.projectId),
	);
	// The open tab wins, even for an archived paper; otherwise skip archives.
	const current =
		(activeRoot &&
			projects.find((project) => contains(project.directory, activeRoot))) ||
		listed.find((project) => project.manifest.projectId === chosenId) ||
		listed[0] ||
		null;
	const currentId = current?.manifest.projectId ?? null;
	const currentDir = current?.directory ?? null;
	useEffect(() => {
		setCurrentWritingProject(vaultPath, currentId, currentDir);
	}, [vaultPath, currentId, currentDir]);
	return { projects, current };
}

function openProject(vaultPath: string, project: ExplicitWritingProject): void {
	setCurrentWritingProject(
		vaultPath,
		project.manifest.projectId,
		project.directory,
	);
	openWritingFile(project.directory, project.root, true);
}

/** Paper switcher row: current project, settings, new project. */
function PaperRow({
	vaultPath,
	project,
	current,
	archived,
	onOpen,
	onDelete,
}: {
	vaultPath: string;
	project: ExplicitWritingProject;
	current: boolean;
	archived: boolean;
	onOpen: () => void;
	onDelete: () => void;
}) {
	const { t } = useTranslation("sidebar");
	const id = project.manifest.projectId;
	return (
		<div
			className={cn(
				"group flex h-8 items-center gap-0.5 rounded-md pr-1 hover:bg-accent",
				current && "bg-accent/60",
			)}
		>
			<button
				type="button"
				aria-current={current ? "true" : undefined}
				className="flex h-full min-w-0 flex-1 items-center gap-2 px-2 text-left text-sm outline-none focus-visible:ring-1 focus-visible:ring-brand/80"
				onClick={onOpen}
			>
				<ScrollText
					className="size-3.5 shrink-0 text-muted-foreground"
					aria-hidden
				/>
				<span className={cn("truncate", archived && "text-muted-foreground")}>
					{project.manifest.name}
				</span>
				{current ? (
					<Check
						className="size-3.5 shrink-0 text-muted-foreground"
						aria-hidden
					/>
				) : null}
			</button>
			{archived ? null : (
				<ProjectSettingsButton vault={vaultPath} project={project} />
			)}
			<TreeRowActionButton
				label={
					archived ? t("writing.papers.unarchive") : t("writing.papers.archive")
				}
				data-ui-action={
					archived ? "writing.paper.unarchive" : "writing.paper.archive"
				}
				onClick={() => setWritingProjectArchived(id, !archived)}
			>
				{archived ? (
					<ArchiveRestore className="size-3.5" aria-hidden />
				) : (
					<Archive className="size-3.5" aria-hidden />
				)}
			</TreeRowActionButton>
			<TreeRowActionButton
				label={t("writing.papers.delete")}
				data-ui-action="writing.paper.delete"
				className="hover:text-destructive"
				onClick={onDelete}
			>
				<Trash2 className="size-3.5" aria-hidden />
			</TreeRowActionButton>
		</div>
	);
}

/**
 * Paper switcher and manager (Papilot's paper menu): open, configure,
 * archive or delete a paper, and create a new one.
 */
export function WritingProjectHeader({
	vaultPath,
	projects,
	current,
}: {
	vaultPath: string;
	projects: ExplicitWritingProject[];
	current: ExplicitWritingProject | null;
}) {
	const { t } = useTranslation(["sidebar", "common"]);
	const archivedIds = useStore(writingTaskStore, (s) => s.archivedProjectIds);
	const [open, setOpen] = useState(false);
	const [creating, setCreating] = useState(false);
	const [archivedOpen, setArchivedOpen] = useState(false);
	const [deleting, setDeleting] = useState<ExplicitWritingProject | null>(null);
	const active = projects.filter(
		(project) => !archivedIds.includes(project.manifest.projectId),
	);
	const archived = projects.filter((project) =>
		archivedIds.includes(project.manifest.projectId),
	);
	const ArchivedDisclosure = archivedOpen ? ChevronDown : ChevronRight;
	const row = (project: ExplicitWritingProject, isArchived: boolean) => (
		<PaperRow
			key={project.manifest.projectId}
			vaultPath={vaultPath}
			project={project}
			current={project === current}
			archived={isArchived}
			onOpen={() => {
				setOpen(false);
				openProject(vaultPath, project);
			}}
			onDelete={() => {
				setOpen(false);
				setDeleting(project);
			}}
		/>
	);
	const confirmDelete = async (project: ExplicitWritingProject) => {
		setDeleting(null);
		try {
			if (!(await trashWritingProject(vaultPath, project.root))) return;
			setWritingProjectArchived(project.manifest.projectId, false);
			const next = active.find((item) => item !== project);
			if (project === current && next) openProject(vaultPath, next);
		} catch (error) {
			notifyError(errorText(error));
		}
	};
	return (
		<div className="flex h-9 shrink-0 items-center gap-1 pr-2 pl-1.5">
			<Popover
				open={open}
				onOpenChange={(next) => {
					setOpen(next);
					if (!next) setCreating(false);
				}}
			>
				<PopoverTrigger asChild>
					<button
						type="button"
						data-ui-action="writing.project.switch"
						aria-label={t("writing.switchProject")}
						title={t("writing.switchProject")}
						className="flex h-7 min-w-0 flex-1 items-center gap-1.5 rounded-md px-1.5 font-medium text-sm outline-none hover:bg-sidebar-accent/80 focus-visible:ring-1 focus-visible:ring-brand/80"
					>
						<ScrollText
							className="size-3.5 shrink-0 text-muted-foreground"
							aria-hidden
						/>
						<span className="truncate">
							{current?.manifest.name ?? t("writing.noProjects")}
						</span>
						<ChevronDown
							className="size-3 shrink-0 text-muted-foreground"
							aria-hidden
						/>
					</button>
				</PopoverTrigger>
				<PopoverContent align="start" className="w-72 gap-0 p-1">
					<div className="px-2 pt-1 pb-1.5 text-muted-foreground text-xs">
						{t("writing.yourProjects")}
					</div>
					<div className="flex max-h-72 flex-col gap-px overflow-y-auto">
						{active.length ? (
							active.map((project) => row(project, false))
						) : (
							<div className="px-2 py-1.5 text-muted-foreground text-sm">
								{t("writing.noProjects")}
							</div>
						)}
						{archived.length ? (
							<>
								<button
									type="button"
									data-ui-action="writing.paper.archived"
									aria-expanded={archivedOpen}
									className="mt-1 flex h-7 items-center gap-1.5 rounded-md px-2 text-muted-foreground text-xs outline-none hover:bg-accent focus-visible:ring-1 focus-visible:ring-brand/80"
									onClick={() => setArchivedOpen(!archivedOpen)}
								>
									<ArchivedDisclosure className="size-3" aria-hidden />
									<span className="flex-1 text-left">
										{t("writing.papers.archived")}
									</span>
									<span className="tabular-nums">{archived.length}</span>
								</button>
								{archivedOpen
									? archived.map((project) => row(project, true))
									: null}
							</>
						) : null}
					</div>
					<div className="mt-1 border-border border-t pt-1">
						{creating ? (
							<div className="p-1">
								<NewProjectForm
									vaultPath={vaultPath}
									parent={joinVaultPath(vaultPath, "thesis")}
									startOpen
									onCreated={() => {
										setCreating(false);
										setOpen(false);
									}}
								/>
							</div>
						) : (
							<button
								type="button"
								data-ui-action="writing.paper.new"
								className="flex h-8 w-full items-center gap-2 rounded-md px-2 text-sm outline-none hover:bg-accent focus-visible:ring-1 focus-visible:ring-brand/80"
								onClick={() => setCreating(true)}
							>
								<Plus className="size-3.5 text-muted-foreground" aria-hidden />
								{t("writing.papers.new")}
							</button>
						)}
					</div>
				</PopoverContent>
			</Popover>
			{current ? (
				<ProjectSettingsButton vault={vaultPath} project={current} />
			) : null}
			<NewProjectButton
				vaultPath={vaultPath}
				parent={joinVaultPath(vaultPath, "thesis")}
			/>
			<Dialog
				open={deleting !== null}
				onOpenChange={(next) => {
					if (!next) setDeleting(null);
				}}
			>
				<DialogContent className="max-w-sm">
					<DialogHeader>
						<DialogTitle>{t("writing.papers.deleteConfirmTitle")}</DialogTitle>
						<DialogDescription>
							{t("writing.papers.deleteConfirmBody", {
								name: deleting?.manifest.name ?? "",
							})}
						</DialogDescription>
					</DialogHeader>
					<DialogFooter>
						<Button
							type="button"
							variant="ghost"
							onClick={() => setDeleting(null)}
						>
							{t("common:cancel")}
						</Button>
						<Button
							type="button"
							variant="destructive"
							data-ui-action="writing.paper.delete.confirm"
							onClick={() => {
								if (deleting) void confirmDelete(deleting);
							}}
						>
							{t("writing.papers.delete")}
						</Button>
					</DialogFooter>
				</DialogContent>
			</Dialog>
		</div>
	);
}

/** Manuscript, history and review entries of the current paper. */
export function WritingProjectNav({
	project,
	filesOpen,
	onToggleFiles,
	files,
}: {
	project: ExplicitWritingProject;
	filesOpen: boolean;
	onToggleFiles: () => void;
	/** The manuscript's file tree, shown right under its row when open. */
	files: ReactNode;
}) {
	const { t } = useTranslation("sidebar");
	const historyActive = useWritingStore((s) => s.historyActive);
	const review = useStore(reviewStore, (s) => s.task);
	const reviewCount = review?.hunks.length ?? 0;
	const Disclosure = filesOpen ? ChevronDown : ChevronRight;
	return (
		<nav className="flex min-h-min flex-col gap-px px-1.5 pb-1">
			<div className={cn(ROW, "shrink-0 pr-1 pl-0")}>
				<button
					type="button"
					data-ui-action="writing.manuscript.files"
					aria-expanded={filesOpen}
					aria-label={t("writing.showFiles")}
					title={t("writing.showFiles")}
					className="flex size-5 shrink-0 items-center justify-center rounded outline-none focus-visible:ring-1 focus-visible:ring-brand/80"
					onClick={onToggleFiles}
				>
					<Disclosure className="size-3" aria-hidden />
				</button>
				<button
					type="button"
					data-ui-action="writing.manuscript.open"
					className="flex min-w-0 flex-1 items-center gap-2 self-stretch outline-none"
					onClick={() => openWritingFile(project.root, project.root)}
				>
					<FileText className="size-3.5 shrink-0" aria-hidden />
					<span className="shrink-0">{t("writing.manuscript")}</span>
					<span className="truncate text-muted-foreground text-xs">
						{project.manifest.mainFile}
					</span>
				</button>
			</div>
			{filesOpen ? files : null}
			<button
				type="button"
				data-ui-action="writing.sidebar.history"
				aria-pressed={historyActive}
				className={cn(
					ROW,
					"shrink-0",
					historyActive && FILE_TREE_ROW_SELECTED_STATE,
				)}
				onClick={() => {
					if (historyActive) {
						closeWritingHistory();
						return;
					}
					openWritingFile(project.root, project.root, true);
					openWritingHistory();
				}}
			>
				<History className="size-3.5 shrink-0" aria-hidden />
				<span className="truncate">{t("writing.versions")}</span>
			</button>
			<button
				type="button"
				data-ui-action="writing.sidebar.review"
				className={cn(ROW, "shrink-0")}
				onClick={() => {
					openWritingFile(project.root, project.root, true);
					if (review) setProjectView("changes");
					else void startWritingReview(project.root);
				}}
			>
				<GitCompare className="size-3.5 shrink-0" aria-hidden />
				<span className="flex-1 truncate">{t("writing.reviewChanges")}</span>
				{reviewCount ? (
					<span className="text-muted-foreground text-xs tabular-nums">
						{reviewCount}
					</span>
				) : null}
			</button>
		</nav>
	);
}

/**
 * A task's name is its conversation's name: rename the Agent history row
 * (the same user override the history panel writes) and drop the old
 * task-only name.
 */
function renameTask(
	task: WritingTask,
	session: AgentSessionRecord,
	title: string,
): void {
	if (renameHistorySessionTitle(session, title) && task.title)
		renameWritingTask(task, "");
}

type TaskRow = {
	task: WritingTask;
	session: AgentSessionRecord;
	title: string;
};

function sessionFingerprint(sessions: readonly AgentSessionRecord[]): string {
	return sessions
		.map((s) => `${s.id}|${s.providerSessionId ?? ""}|${s.status}|${s.title}`)
		.join("\n");
}

function useProjectTasks(projectId: string): TaskRow[] {
	const { t } = useTranslation("sidebar");
	const tasks = useStore(writingTaskStore, (s) => s.tasks);
	// Stream flushes replace the sessions array; re-read only when rows change.
	const fingerprint = useSyncExternalStore(agentSessionStore.subscribe, () =>
		sessionFingerprint(agentSessionStore.getState().sessions),
	);
	// biome-ignore lint/correctness/useExhaustiveDependencies: the fingerprint is the re-read signal for the session list.
	return useMemo(() => {
		const rows: TaskRow[] = [];
		for (const session of agentSessionStore.getState().sessions) {
			const task = taskForSession(tasks, session);
			if (!task || task.projectId !== projectId) continue;
			if (rows.some((row) => row.task === task)) continue;
			rows.push({
				task,
				session,
				title: session.title || task.title || t("writing.tasks.untitled"),
			});
		}
		return rows.sort(
			(a, b) =>
				(a.task.pinnedAt ? 0 : 1) - (b.task.pinnedAt ? 0 : 1) ||
				(a.task.pinnedAt ?? 0) - (b.task.pinnedAt ?? 0) ||
				b.session.startedAt.localeCompare(a.session.startedAt),
		);
	}, [tasks, projectId, fingerprint, t]);
}

/** Recent conversations that are no task yet (the list actions can add them). */
function useUntaggedSessions(): AgentSessionRecord[] {
	const tasks = useStore(writingTaskStore, (s) => s.tasks);
	const fingerprint = useSyncExternalStore(agentSessionStore.subscribe, () =>
		sessionFingerprint(agentSessionStore.getState().sessions),
	);
	// biome-ignore lint/correctness/useExhaustiveDependencies: the fingerprint is the re-read signal for the session list.
	return useMemo(
		() =>
			agentSessionStore
				.getState()
				.sessions.filter((session) => !taskForSession(tasks, session))
				.slice(0, 8),
		[tasks, fingerprint],
	);
}

/**
 * Delete the task and its conversation. The rail panel deletes it like the
 * history list does (it also resets an open composer); without a mounted
 * panel the history helper does it directly.
 */
function deleteTask(task: WritingTask, session: AgentSessionRecord): void {
	removeWritingTask(task);
	if (agentPanelRequestStore.getState().listening) {
		requestAgentPanel({ kind: "delete", sessionId: session.id });
		return;
	}
	void deleteHistorySession(session, writingTaskStore.getState().vault).then(
		(result) => {
			if (result.agentError)
				notifyError(i18n.t("agent:history.deleteAgentFailed"), {
					description: result.agentError,
				});
		},
		(error: unknown) =>
			notifyError(errorText(error) || i18n.t("agent:history.deleteFailed")),
	);
}

function showAgentRail(): void {
	if (!uiStore.getState().featurePoppedOut.agent) openRightTabInRail("agent");
}

function TaskListRow({ row, active }: { row: TaskRow; active: boolean }) {
	const { t } = useTranslation(["sidebar", "common"]);
	const [editing, setEditing] = useState(false);
	const [confirmDelete, setConfirmDelete] = useState(false);
	const { task, session } = row;
	const commit = (value: string) => {
		setEditing(false);
		if (value.trim() !== row.title) renameTask(task, session, value);
	};
	if (editing)
		return (
			<Input
				autoFocus
				defaultValue={row.title}
				aria-label={t("writing.tasks.rename")}
				className="h-7 text-sm"
				onBlur={(event) => commit(event.currentTarget.value)}
				onKeyDown={(event) => {
					if (event.key === "Enter") commit(event.currentTarget.value);
					if (event.key === "Escape") setEditing(false);
				}}
			/>
		);
	return (
		<div
			className={cn(
				ROW,
				"group relative pr-1",
				active && FILE_TREE_ROW_SELECTED_STATE,
			)}
		>
			<button
				type="button"
				aria-current={active ? "true" : undefined}
				className="flex min-w-0 flex-1 items-center gap-1.5 self-stretch outline-none"
				onClick={() => {
					showAgentRail();
					requestAgentPanel({ kind: "open", sessionId: session.id });
				}}
				onDoubleClick={() => setEditing(true)}
			>
				{task.pinnedAt ? (
					<Pin className="size-3 shrink-0 opacity-70" aria-hidden />
				) : null}
				<span className="min-w-0 flex-1 truncate text-left">{row.title}</span>
				{session.status === "running" ? (
					<Loader2
						className="size-3 shrink-0 animate-spin"
						aria-label={t("writing.tasks.running")}
					/>
				) : null}
				{session.agentName ? (
					<span className="max-w-[40%] shrink-0 truncate text-xs opacity-60">
						{session.agentName}
					</span>
				) : null}
			</button>
			<DropdownMenu>
				<DropdownMenuTrigger asChild>
					{/* Bare icon on the row's own material, like tree row actions. */}
					<button
						type="button"
						data-ui-action="writing.task.more"
						aria-label={t("writing.tasks.more", { title: row.title })}
						className="flex size-5 shrink-0 items-center justify-center rounded text-current opacity-0 outline-none transition-opacity group-hover:opacity-70 hover:opacity-100! focus-visible:opacity-100 focus-visible:ring-1 focus-visible:ring-brand/80 aria-expanded:opacity-100"
					>
						<Ellipsis className="size-3.5" aria-hidden />
					</button>
				</DropdownMenuTrigger>
				<DropdownMenuContent align="end" className="min-w-36">
					{task.archived ? (
						<DropdownMenuItem
							onSelect={() => setWritingTaskArchived(task, false)}
						>
							<ArchiveRestore className="size-3.5" aria-hidden />
							{t("writing.tasks.unarchive")}
						</DropdownMenuItem>
					) : (
						<>
							<DropdownMenuItem onSelect={() => setEditing(true)}>
								<Pencil className="size-3.5" aria-hidden />
								{t("writing.tasks.rename")}
							</DropdownMenuItem>
							<DropdownMenuItem onSelect={() => toggleWritingTaskPin(task)}>
								{task.pinnedAt ? (
									<PinOff className="size-3.5" aria-hidden />
								) : (
									<Pin className="size-3.5" aria-hidden />
								)}
								{task.pinnedAt
									? t("writing.tasks.unpin")
									: t("writing.tasks.pin")}
							</DropdownMenuItem>
							<DropdownMenuItem
								onSelect={() => setWritingTaskArchived(task, true)}
							>
								<Archive className="size-3.5" aria-hidden />
								{t("writing.tasks.archive")}
							</DropdownMenuItem>
						</>
					)}
					<DropdownMenuSeparator />
					<DropdownMenuItem
						variant="destructive"
						data-ui-action="writing.task.delete"
						onSelect={() => setConfirmDelete(true)}
					>
						<Trash2 className="size-3.5" aria-hidden />
						{t("writing.tasks.delete")}
					</DropdownMenuItem>
				</DropdownMenuContent>
			</DropdownMenu>
			<Dialog open={confirmDelete} onOpenChange={setConfirmDelete}>
				<DialogContent className="max-w-sm">
					<DialogHeader>
						<DialogTitle>{t("writing.tasks.deleteConfirmTitle")}</DialogTitle>
						<DialogDescription>
							{t("writing.tasks.deleteConfirmBody", { title: row.title })}
						</DialogDescription>
					</DialogHeader>
					<DialogFooter>
						<Button
							type="button"
							variant="ghost"
							onClick={() => setConfirmDelete(false)}
						>
							{t("common:cancel")}
						</Button>
						<Button
							type="button"
							variant="destructive"
							data-ui-action="writing.task.delete.confirm"
							onClick={() => {
								setConfirmDelete(false);
								deleteTask(task, session);
							}}
						>
							{t("writing.tasks.delete")}
						</Button>
					</DialogFooter>
				</DialogContent>
			</Dialog>
		</div>
	);
}

function TaskSection({
	label,
	children,
}: {
	label: string;
	children: ReactNode;
}) {
	return (
		<div className="flex flex-col gap-px">
			<div className="px-2.5 pt-2 pb-1 text-muted-foreground text-xs">
				{label}
			</div>
			{children}
		</div>
	);
}

/** New task, search and the paper's task list (archived tasks folded away). */
export function WritingTaskList({
	project,
}: {
	project: ExplicitWritingProject;
}) {
	const { t } = useTranslation("sidebar");
	const projectId = project.manifest.projectId;
	const rows = useProjectTasks(projectId);
	const untagged = useUntaggedSessions();
	const activeId = useStore(agentSessionStore, (s) => s.activeTabId);
	const [query, setQuery] = useState("");
	const [archivedOpen, setArchivedOpen] = useState(false);
	useEffect(() => watchWritingTaskSessions(), []);
	// Earlier builds kept the task name apart; move it onto the conversation.
	useEffect(() => {
		for (const row of rows)
			if (row.task.title && row.task.title !== row.session.title)
				renameTask(row.task, row.session, row.task.title);
	}, [rows]);
	const needle = query.trim().toLowerCase();
	const matching = needle
		? rows.filter((row) => row.title.toLowerCase().includes(needle))
		: rows;
	const current = matching.filter((row) => !row.task.archived);
	const archived = matching.filter((row) => row.task.archived);
	const ArchivedDisclosure = archivedOpen ? ChevronDown : ChevronRight;
	return (
		<div className="flex min-h-24 flex-1 flex-col border-sidebar-border border-t pt-1.5">
			<div className="flex shrink-0 flex-col gap-1 px-1.5">
				<button
					type="button"
					data-ui-action="writing.task.new"
					className={ROW}
					onClick={() => {
						markNextWritingTask(projectId, project.directory);
						showAgentRail();
						requestAgentPanel({ kind: "new" });
					}}
				>
					<Plus className="size-3.5 shrink-0" aria-hidden />
					<span className="truncate">{t("writing.tasks.new")}</span>
				</button>
				<div className="flex items-center gap-1">
					<div className="relative min-w-0 flex-1">
						<Search
							className="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-muted-foreground"
							aria-hidden
						/>
						<Input
							value={query}
							onChange={(event) => setQuery(event.target.value)}
							data-ui-action="writing.task.search"
							aria-label={t("writing.tasks.search")}
							placeholder={t("writing.tasks.search")}
							className="h-7 pl-7 text-sm"
						/>
					</div>
					<DropdownMenu>
						<DropdownMenuTrigger asChild>
							<Button
								type="button"
								size="icon-sm"
								variant="ghost"
								data-ui-action="writing.task.listActions"
								aria-label={t("writing.tasks.actions")}
								title={t("writing.tasks.actions")}
							>
								<Ellipsis className="size-3.5" aria-hidden />
							</Button>
						</DropdownMenuTrigger>
						<DropdownMenuContent align="end" className="min-w-36">
							<DropdownMenuItem
								disabled={!rows.some((row) => !row.task.archived)}
								onSelect={() => archiveProjectTasks(projectId)}
							>
								<Archive className="size-3.5" aria-hidden />
								{t("writing.tasks.archiveAll")}
							</DropdownMenuItem>
							<DropdownMenuSeparator />
							<DropdownMenuItem onSelect={() => setArchivedOpen(true)}>
								<ArchiveRestore className="size-3.5" aria-hidden />
								{t("writing.tasks.archived")}
							</DropdownMenuItem>
							{untagged.length ? (
								<>
									<DropdownMenuSeparator />
									<DropdownMenuLabel className="text-muted-foreground text-xs">
										{t("writing.tasks.addFromHistory")}
									</DropdownMenuLabel>
									{untagged.map((session) => (
										<DropdownMenuItem
											key={session.id}
											onSelect={() =>
												addSessionToWritingTasks(projectId, session)
											}
										>
											<Plus className="size-3.5" aria-hidden />
											<span className="max-w-56 truncate">
												{session.title || t("writing.tasks.untitled")}
											</span>
										</DropdownMenuItem>
									))}
								</>
							) : null}
						</DropdownMenuContent>
					</DropdownMenu>
				</div>
			</div>
			<div className="min-h-0 flex-1 overflow-y-auto px-1.5 pb-2">
				<TaskSection label={t("writing.tasks.title")}>
					{current.length ? (
						current.map((row) => (
							<TaskListRow
								key={row.session.id}
								row={row}
								active={row.session.id === activeId}
							/>
						))
					) : (
						<div className="px-2.5 py-1 text-muted-foreground text-xs">
							{t("writing.tasks.empty")}
						</div>
					)}
				</TaskSection>
				{archived.length ? (
					<div className="mt-1 flex flex-col gap-px">
						<button
							type="button"
							data-ui-action="writing.task.archived"
							aria-expanded={archivedOpen}
							className={cn(ROW, "text-xs")}
							onClick={() => setArchivedOpen((open) => !open)}
						>
							<ArchivedDisclosure className="size-3 shrink-0" aria-hidden />
							<span className="flex-1 truncate">
								{t("writing.tasks.archived")}
							</span>
							<span className="tabular-nums">{archived.length}</span>
						</button>
						{archivedOpen
							? archived.map((row) => (
									<TaskListRow
										key={row.session.id}
										row={row}
										active={row.session.id === activeId}
									/>
								))
							: null}
					</div>
				) : null}
			</div>
		</div>
	);
}

const FILES_OPEN_KEY = "agentero.writingFilesOpen.v1";

function findNode(nodes: readonly FileNode[], path: string): FileNode | null {
	const key = pathKey(path);
	for (const node of nodes) {
		const nodeKey = pathKey(node.path);
		if (nodeKey === key) return node;
		if (node.children && key.startsWith(`${nodeKey}/`))
			return findNode(node.children, path);
	}
	return null;
}

/**
 * The whole writing rail. `renderFiles` draws the shared file tree for the
 * current paper's files, so renames, moves and deletes keep working.
 */
export function WritingRail({
	vaultPath,
	renderFiles,
}: {
	vaultPath: string;
	renderFiles: (nodes: FileNode[]) => ReactNode;
}) {
	const { t } = useTranslation("sidebar");
	// Tasks are stored per Vault; without this they would live in memory only.
	useEffect(() => bindWritingTasks(vaultPath), [vaultPath]);
	const { projects, current } = useWritingProjects(vaultPath);
	const [filesOpen, setFilesOpen] = useState(() =>
		readJsonStorage(FILES_OPEN_KEY, false),
	);
	const projectNode = useVaultStore((s) =>
		current ? findNode(s.tree, current.directory) : null,
	);
	useEffect(() => {
		if (filesOpen && projectNode?.childrenPending)
			void loadDirChildren(projectNode.path);
	}, [filesOpen, projectNode]);
	return (
		<>
			<WritingProjectHeader
				vaultPath={vaultPath}
				projects={projects}
				current={current}
			/>
			{current ? (
				<>
					<WritingProjectNav
						project={current}
						filesOpen={filesOpen}
						onToggleFiles={() => {
							setFilesOpen(!filesOpen);
							writeJsonStorage(FILES_OPEN_KEY, !filesOpen);
						}}
						files={
							<div
								className="flex min-h-8 flex-col pl-3"
								// Fit the top-level files; deeper folders scroll inside. In a
								// short window the list gives way before the tasks do.
								style={{
									flexBasis: `${Math.min(Math.max(projectNode?.children?.length ?? 1, 1), 8) * 1.75 + 0.25}rem`,
								}}
							>
								{renderFiles(projectNode?.children ?? [])}
							</div>
						}
					/>
					<WritingTaskList project={current} />
				</>
			) : (
				<div className="flex-1 px-4 py-3 text-muted-foreground text-xs">
					{t("writing.noProjectsHint")}
				</div>
			)}
		</>
	);
}
