import { save } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { FileArchive } from "lucide-react";
import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import {
	SettingsGroup,
	SettingsRow,
} from "@/components/settings/settings-layout";
import { Button } from "@/components/ui/button";
import {
	Dialog,
	DialogContent,
	DialogDescription,
	DialogFooter,
	DialogHeader,
	DialogTitle,
	DialogTrigger,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { copyTextToClipboard } from "@/lib/core/clipboard";
import { notifyError, notifySuccess } from "@/lib/core/notify";
import { readJsonStorage, writeJsonStorage } from "@/lib/core/storage";

const DEFAULT_REPO = "poco-ai/Agentero";
const REPOSITORY_KEY = "agentero.diagnostics.githubRepository.v1";
const GITHUB_REPOSITORY = /^[a-z\d](?:[a-z\d-]{0,38})\/[a-z\d_.-]{1,100}$/i;

type Draft = { title: string; body: string };
type Preview = {
	version: string;
	platform: string;
	architecture: string;
	recentErrorCount: number;
	errorGroups: { operation: string; count: number }[];
};

type AboutDiagnosticsProps = {
	loadPreview: () => Promise<Preview>;
	exportBundle: (path: string, draft: Draft) => Promise<unknown>;
};

export function AboutDiagnostics({
	loadPreview,
	exportBundle,
}: AboutDiagnosticsProps) {
	const { t } = useTranslation("settings", { keyPrefix: "about.diagnostics" });
	const titleId = useId();
	const bodyId = useId();
	const repoId = useId();
	const pathId = useId();
	const [open, setOpen] = useState(false);
	const [busy, setBusy] = useState(false);
	const [draft, setDraft] = useState<Draft | null>(null);
	const [path, setPath] = useState("");
	const [repo, setRepo] = useState(() => {
		const stored = readJsonStorage<unknown>(REPOSITORY_KEY, DEFAULT_REPO);
		return typeof stored === "string" && GITHUB_REPOSITORY.test(stored)
			? stored
			: DEFAULT_REPO;
	});

	async function openDraft() {
		setOpen(true);
		if (draft) return;
		setBusy(true);
		try {
			const info = await loadPreview();
			const env = t("draft.environmentLine", info);
			const summary = [
				t("draft.errorCount", { count: info.recentErrorCount }),
				...info.errorGroups.map(({ operation, count }) => {
					const label = operation.replace(/[\r\n`]/g, " ");
					return `- \`${label}\` × ${count}`;
				}),
			].join("\n");
			setDraft({
				title: "",
				body: [
					`## ${t("draft.steps")}\n\n1. `,
					`## ${t("draft.expected")}\n\n`,
					`## ${t("draft.actual")}\n\n`,
					`## ${t("draft.environment")}\n\n${env}`,
					`## ${t("draft.summary")}\n\n${summary}`,
				].join("\n\n"),
			});
		} catch {
			notifyError(t("previewFailed"));
			setOpen(false);
		} finally {
			setBusy(false);
		}
	}

	async function exportZip() {
		if (!draft || busy) return;
		setBusy(true);
		try {
			const destination =
				path.trim() ||
				(await save({
					defaultPath: `agentero-diagnostics-${new Date().toISOString().slice(0, 10)}.zip`,
					filters: [{ name: t("zip"), extensions: ["zip"] }],
				}));
			if (!destination) return;
			await exportBundle(destination, {
				...draft,
				title: draft.title.trim() || t("draft.defaultTitle"),
			});
			setPath(destination);
			notifySuccess(t("exported"));
		} catch {
			notifyError(t("exportFailed"));
		} finally {
			setBusy(false);
		}
	}

	function copyDraft() {
		if (!draft) return;
		const title = draft.title.trim() || t("draft.defaultTitle");
		void copyTextToClipboard(`# ${title}\n\n${draft.body}`, {
			successMessage: t("copied"),
			errorMessage: t("copyFailed"),
		});
	}

	async function openIssue() {
		const repository = repo.trim();
		if (
			!GITHUB_REPOSITORY.test(repository) ||
			/\/(?:\.|\.\.)$/.test(repository)
		) {
			notifyError(t("invalidRepository"));
			return;
		}
		try {
			await openUrl(`https://github.com/${repository}/issues/new`);
			if (!writeJsonStorage(REPOSITORY_KEY, repository))
				notifyError(t("saveRepositoryFailed"));
		} catch {
			notifyError(t("openFailed"));
		}
	}

	return (
		<Dialog
			open={open}
			onOpenChange={(next) => (next ? void openDraft() : setOpen(false))}
		>
			<SettingsGroup>
				<SettingsRow
					label={
						<span className="inline-flex items-center gap-1.5">
							<FileArchive
								className="size-3.5 shrink-0 text-muted-foreground"
								aria-hidden
							/>
							{t("label")}
						</span>
					}
				>
					<DialogTrigger asChild>
						<Button
							size="sm"
							variant="outline"
							data-ui-action="settings.about.diagnostics.open"
						>
							{t("label")}
						</Button>
					</DialogTrigger>
				</SettingsRow>
			</SettingsGroup>
			<DialogContent className="max-h-[85vh] grid-rows-[auto_minmax(0,1fr)_auto] sm:max-w-xl">
				<DialogHeader>
					<DialogTitle>{t("label")}</DialogTitle>
					<DialogDescription>{t("description")}</DialogDescription>
				</DialogHeader>
				{draft ? (
					<div className="grid gap-3 overflow-y-auto p-1">
						<div className="grid gap-1.5">
							<Label htmlFor={titleId}>{t("issueTitle")}</Label>
							<Input
								id={titleId}
								data-ui-action="settings.about.diagnostics.title"
								placeholder={t("draft.defaultTitle")}
								value={draft.title}
								maxLength={240}
								onChange={(event) =>
									setDraft({ ...draft, title: event.target.value })
								}
							/>
						</div>
						<div className="grid gap-1.5">
							<Label htmlFor={bodyId}>{t("issueDraft")}</Label>
							<Textarea
								id={bodyId}
								data-ui-action="settings.about.diagnostics.draft"
								value={draft.body}
								maxLength={6000}
								rows={9}
								onChange={(event) =>
									setDraft({ ...draft, body: event.target.value })
								}
							/>
						</div>
						<div className="grid gap-1.5">
							<Label htmlFor={repoId}>{t("repository")}</Label>
							<Input
								id={repoId}
								data-ui-action="settings.about.diagnostics.repository"
								placeholder={DEFAULT_REPO}
								value={repo}
								onChange={(event) => setRepo(event.target.value)}
							/>
						</div>
						<div className="grid gap-1.5">
							<Label htmlFor={pathId}>{t("path")}</Label>
							<Input
								id={pathId}
								data-ui-action="settings.about.diagnostics.path"
								placeholder={t("pathHint")}
								value={path}
								onChange={(event) => setPath(event.target.value)}
							/>
						</div>
					</div>
				) : (
					<p role="status" className="text-muted-foreground">
						{t("loading")}
					</p>
				)}
				<DialogFooter className="sm:flex-wrap">
					<Button
						type="button"
						variant="outline"
						disabled={!draft}
						data-ui-action="settings.about.diagnostics.copy"
						onClick={copyDraft}
					>
						{t("copy")}
					</Button>
					<Button
						type="button"
						variant="outline"
						disabled={!draft}
						data-ui-action="settings.about.diagnostics.openGithub"
						onClick={() => void openIssue()}
					>
						{t("openGithub")}
					</Button>
					<Button
						type="button"
						disabled={!draft || busy}
						data-ui-action="settings.about.diagnostics.export"
						onClick={() => void exportZip()}
					>
						{t("export")}
					</Button>
				</DialogFooter>
			</DialogContent>
		</Dialog>
	);
}
