import { Check, Folder, FolderOpen, ScrollText } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { InputGroupButton } from "@/components/ui/input-group";
import {
	Popover,
	PopoverContent,
	PopoverTrigger,
} from "@/components/ui/popover";
import {
	agentSessionStore,
	useAgentSessionStore,
	useAgentSessionStoreApi,
} from "@/lib/agent/agent-session-store";
import { newConversationWorkingDir } from "@/lib/agent/working-dir";
import { logger } from "@/lib/core/logger";
import { notifyError } from "@/lib/core/notify";
import { basenameOf, displayPath, normalizePath } from "@/lib/core/path";
import { joinVaultPath } from "@/lib/vault/path";
import { isRemoteVaultHandle } from "@/lib/vault/remote/remote-vault";
import { vaultStore } from "@/lib/vault/store";
import { workspaceModeStore } from "@/lib/workspace/mode";
import { writingTaskStore } from "@/lib/writing/tasks";

function sameDir(a: string, b: string): boolean {
	const key = (path: string) => {
		const normalized = normalizePath(displayPath(path));
		return /^(?:[a-z]:\/|\/\/)/i.test(normalized)
			? normalized.toLowerCase()
			: normalized;
	};
	return key(a) === key(b);
}

function isAbsolute(path: string): boolean {
	return /^(?:[a-z]:[\\/]|[\\/]{2}|\/)/i.test(path);
}

const ROW =
	"flex h-8 w-full items-center gap-2 rounded-md px-2 text-left text-sm outline-none hover:bg-accent focus-visible:ring-1 focus-visible:ring-brand/80";

/**
 * Folder the conversation runs in. A new conversation can pick the Vault
 * root, the current paper or any folder (system picker or a typed path);
 * once it starts, the folder is shown and stays fixed.
 */
export function ComposerWorkingDir() {
	const { t } = useTranslation("agent");
	const vaultPath = useStore(vaultStore, (s) => s.vaultPath);
	const isDraft = useAgentSessionStore((s) => s.activeTabId === "draft");
	const sessionDir = useAgentSessionStore(
		(s) => s.sessions.find((item) => item.id === s.activeTabId)?.workingDir,
	);
	const sessionStore = useAgentSessionStoreApi();
	const draft = useAgentSessionStore((s) => s.draftWorkingDir);
	const draftEpoch = useAgentSessionStore((s) => s.draftEpoch);
	const paperDir = useStore(writingTaskStore, (s) =>
		s.vault === vaultPath ? s.currentProjectDir : null,
	);
	// Re-read the task default when the mode, paper or pending task changes.
	useStore(workspaceModeStore, (s) => s.mode);
	useStore(writingTaskStore, (s) => s.pendingProjectDir);
	const [openScope, setOpenScope] = useState<string | null>(null);
	const [typed, setTyped] = useState("");
	if (!vaultPath || isRemoteVaultHandle(vaultPath)) return null;
	const scope = JSON.stringify([vaultPath, draftEpoch]);
	const setOpen = (open: boolean) => {
		setOpenScope(open ? scope : null);
		if (open) setTyped("");
	};
	const dir = isDraft
		? (newConversationWorkingDir(
				vaultPath,
				draft,
				sessionStore === agentSessionStore,
			) ?? vaultPath)
		: (sessionDir ?? vaultPath);
	const label = sameDir(dir, vaultPath)
		? t("composer.workingDir.vault")
		: basenameOf(normalizePath(dir));
	const title = t("composer.workingDir.title", { path: displayPath(dir) });
	if (!isDraft) {
		return (
			<span
				role="status"
				aria-label={title}
				className="flex h-6 min-w-0 max-w-[7rem] items-center gap-1 px-1 text-muted-foreground text-xs"
				title={title}
				data-ui-action="agent.workingDir.current"
			>
				<Folder className="size-3.5 shrink-0" aria-hidden />
				{/* Narrow composer: folder icon only; the full path stays in title/aria. */}
				<span className="hidden truncate @md/composer:block">{label}</span>
			</span>
		);
	}
	const choose = (next: string) => {
		if (
			vaultStore.getState().vaultPath !== vaultPath ||
			sessionStore.getState().activeTabId !== "draft" ||
			sessionStore.getState().draftEpoch !== draftEpoch
		)
			return;
		sessionStore.setState({
			draftWorkingDir: { vault: vaultPath, path: next },
		});
		setOpen(false);
		setTyped("");
	};
	const browse = async () => {
		try {
			const { open: pickFolder } = await import("@tauri-apps/plugin-dialog");
			const picked = await pickFolder({ directory: true, defaultPath: dir });
			if (typeof picked === "string") choose(picked);
		} catch (error) {
			logger.warn("agent working folder picker failed", { error });
			notifyError(String(error));
		}
	};
	const applyTyped = () => {
		const path = typed.trim();
		if (!path) return;
		choose(isAbsolute(path) ? path : joinVaultPath(vaultPath, path));
	};
	const option = (
		key: string,
		target: string,
		text: string,
		Icon: typeof Folder,
	) => (
		<button
			type="button"
			data-ui-action={`agent.workingDir.${key}`}
			className={ROW}
			title={displayPath(target)}
			onClick={() => choose(target)}
		>
			<Icon className="size-3.5 shrink-0 text-muted-foreground" aria-hidden />
			<span className="min-w-0 flex-1 truncate">{text}</span>
			{sameDir(dir, target) ? (
				<Check
					className="size-3.5 shrink-0 text-muted-foreground"
					aria-hidden
				/>
			) : null}
		</button>
	);
	return (
		<Popover open={openScope === scope} onOpenChange={setOpen}>
			<PopoverTrigger asChild>
				<InputGroupButton
					type="button"
					size="xs"
					variant="ghost"
					data-ui-action="agent.workingDir.open"
					aria-label={title}
					title={title}
					className="min-w-0 max-w-[7rem] gap-1 px-1.5 text-muted-foreground text-xs"
				>
					<Folder className="size-3.5 shrink-0" aria-hidden />
					<span className="hidden truncate @md/composer:block">{label}</span>
				</InputGroupButton>
			</PopoverTrigger>
			<PopoverContent
				align="start"
				collisionPadding={8}
				className="w-[min(18rem,calc(100vw-1rem))] gap-0 p-1"
			>
				<div className="px-2 pt-1 pb-1.5 text-muted-foreground text-xs">
					{t("composer.workingDir.heading")}
				</div>
				{option("vault", vaultPath, t("composer.workingDir.vault"), Folder)}
				{paperDir && !sameDir(paperDir, vaultPath)
					? option(
							"paper",
							paperDir,
							t("composer.workingDir.paper", {
								name: basenameOf(normalizePath(paperDir)),
							}),
							ScrollText,
						)
					: null}
				{!sameDir(dir, vaultPath) && !(paperDir && sameDir(dir, paperDir))
					? option("picked", dir, basenameOf(normalizePath(dir)), Folder)
					: null}
				<button
					type="button"
					data-ui-action="agent.workingDir.browse"
					className={ROW}
					onClick={() => {
						setOpen(false);
						void browse();
					}}
				>
					<FolderOpen
						className="size-3.5 shrink-0 text-muted-foreground"
						aria-hidden
					/>
					<span className="truncate">{t("composer.workingDir.browse")}</span>
				</button>
				<form
					className="mt-1 border-border border-t px-1 pt-1.5 pb-0.5"
					onSubmit={(event) => {
						event.preventDefault();
						applyTyped();
					}}
				>
					<input
						data-ui-action="agent.workingDir.path"
						aria-label={t("composer.workingDir.path")}
						placeholder={t("composer.workingDir.path")}
						value={typed}
						onChange={(event) => setTyped(event.target.value)}
						onKeyDown={(event) => {
							// A scripted Enter does not submit the form; apply the path here.
							if (event.key !== "Enter" || event.nativeEvent.isComposing)
								return;
							event.preventDefault();
							applyTyped();
						}}
						className="h-7 w-full rounded-md border border-border bg-transparent px-2 text-xs outline-none focus-visible:ring-1 focus-visible:ring-brand/80"
					/>
				</form>
			</PopoverContent>
		</Popover>
	);
}
