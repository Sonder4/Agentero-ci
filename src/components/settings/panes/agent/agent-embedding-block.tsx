import { Loader2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import {
	SettingsGroup,
	SettingsRow,
	SettingsSectionLabel,
} from "@/components/settings/settings-layout";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
	Select,
	SelectContent,
	SelectItem,
	SelectTrigger,
	SelectValue,
} from "@/components/ui/select";
import { commands } from "@/lib/core/bindings";
import { errorText } from "@/lib/core/error";
import { callApi } from "@/lib/core/ipc";
import { notifyError } from "@/lib/core/notify";
import { isSecretMask } from "@/lib/core/secret-mask";
import { isTauri, isWindows } from "@/lib/core/tauri";
import { cn } from "@/lib/core/utils";
import { probeEmbedding } from "@/lib/recommend";
import type { AppSettings, EmbeddingSettings } from "@/lib/settings";

export function AgentEmbeddingBlock({
	settings,
	patch,
}: {
	settings: AppSettings;
	patch: (p: Partial<AppSettings>) => void;
}) {
	const { t } = useTranslation("settings");
	// Embedding endpoint (BYOK) — local draft, committed on blur. apiKey may be a
	// host `*` mask on load; sending it back unchanged keeps the stored secret.
	const embedding = settings.embedding;
	const [embDraft, setEmbDraft] = useState<EmbeddingSettings>(() => ({
		...embedding,
	}));
	useEffect(() => {
		setEmbDraft({ ...embedding });
	}, [embedding]);
	const commitEmbedding = useCallback(
		(next: Partial<EmbeddingSettings>) => {
			patch({ embedding: { ...settings.embedding, ...next } });
		},
		[patch, settings.embedding],
	);
	// The built-in source stays implemented, but it is no longer offered here.
	useEffect(() => {
		if (embedding.source !== "builtin") return;
		commitEmbedding({ source: "custom" });
	}, [embedding.source, commitEmbedding]);
	const [embProbeBusy, setEmbProbeBusy] = useState(false);
	const [embProbeStatus, setEmbProbeStatus] = useState<
		"idle" | "probing" | "ok" | "failed" | "unconfigured"
	>("idle");
	// Auto-flip the dot to "unconfigured" when the draft lacks a baseUrl/model
	// (and we're not in the middle of a probe). Otherwise keep the last status.
	// The built-in source has no endpoint to test, so it is skipped entirely.
	useEffect(() => {
		if (embProbeBusy) return;
		if (embDraft.source !== "custom") return;
		if (!embDraft.baseUrl.trim() || !embDraft.model.trim()) {
			setEmbProbeStatus("unconfigured");
		} else if (embProbeStatus === "unconfigured") {
			setEmbProbeStatus("idle");
		}
	}, [
		embDraft.source,
		embDraft.baseUrl,
		embDraft.model,
		embProbeBusy,
		embProbeStatus,
	]);
	const runEmbProbe = useCallback(async () => {
		const baseUrl = embDraft.baseUrl.trim();
		const model = embDraft.model.trim();
		if (!baseUrl || !model) return;
		setEmbProbeBusy(true);
		setEmbProbeStatus("probing");
		try {
			// Skip the apiKey override when the user has not typed a new key
			// (empty or Host `*` mask) so the Host falls back to the stored secret.
			const apiKey = embDraft.apiKey.trim();
			await probeEmbedding({
				baseUrl,
				apiKey: apiKey && !isSecretMask(apiKey) ? apiKey : undefined,
				model,
			});
			setEmbProbeStatus("ok");
		} catch {
			setEmbProbeStatus("failed");
		} finally {
			setEmbProbeBusy(false);
		}
	}, [embDraft.apiKey, embDraft.baseUrl, embDraft.model]);

	function embProbeDotClass(status: typeof embProbeStatus): string {
		switch (status) {
			case "ok":
				return "bg-emerald-500";
			case "failed":
				return "bg-destructive";
			case "probing":
				return "bg-amber-500 animate-pulse";
			case "unconfigured":
				return "bg-muted-foreground/35";
			default:
				return "bg-muted-foreground/50";
		}
	}

	const isCustomSource = embDraft.source === "custom";

	return (
		<>
			{/* Embedding endpoint (BYOK) for arxiv daily recommendation & semantic features. */}
			<div className="mb-1.5 mt-4 flex items-center justify-between gap-2">
				<SettingsSectionLabel className="mb-0 px-0">
					{t("agent.embedding.section")}
				</SettingsSectionLabel>
				{isCustomSource ? (
					<div className="flex items-center gap-2">
						{/* Dot + visible label: a bare gray dot read as noise. */}
						<span
							role="status"
							data-ui-action="settings.agent.embedding.probeStatus"
							className="inline-flex items-center gap-1.5 text-muted-foreground text-xs"
						>
							<span
								aria-hidden
								className={cn(
									"size-1.5 shrink-0 rounded-full",
									embProbeDotClass(embProbeStatus),
								)}
							/>
							{t(
								`agent.embedding.probeStatus.${embProbeStatus}` as "agent.embedding.probeStatus.idle",
							)}
						</span>
						<Button
							type="button"
							variant="outline"
							size="sm"
							disabled={
								embProbeBusy ||
								!embDraft.baseUrl.trim() ||
								!embDraft.model.trim()
							}
							onClick={() => void runEmbProbe()}
						>
							{embProbeBusy ? (
								<Loader2 className="size-3.5 animate-spin" aria-hidden />
							) : null}
							{embProbeBusy
								? t("agent.embedding.testing")
								: t("agent.embedding.test")}
						</Button>
					</div>
				) : null}
			</div>
			<SettingsGroup>
				<SettingsRow
					label={t("agent.embedding.source.label")}
					htmlFor="agent-embedding-source"
				>
					<Select
						value={embDraft.source}
						onValueChange={(value) => {
							if (value !== "custom") return;
							setEmbDraft((prev) => ({ ...prev, source: value }));
							commitEmbedding({ source: value });
						}}
					>
						<SelectTrigger
							id="agent-embedding-source"
							size="sm"
							className="w-56"
						>
							<SelectValue />
						</SelectTrigger>
						<SelectContent>
							<SelectItem value="custom">
								{t("agent.embedding.source.custom")}
							</SelectItem>
						</SelectContent>
					</Select>
				</SettingsRow>
				{isCustomSource ? (
					<>
						<SettingsRow
							label={t("agent.embedding.baseUrl.label")}
							htmlFor="agent-embedding-base-url"
						>
							<Input
								id="agent-embedding-base-url"
								value={embDraft.baseUrl}
								onChange={(e) =>
									setEmbDraft((prev) => ({ ...prev, baseUrl: e.target.value }))
								}
								onBlur={() => {
									const trimmed = embDraft.baseUrl.trim().replace(/\/+$/, "");
									if (trimmed !== settings.embedding.baseUrl) {
										commitEmbedding({ baseUrl: trimmed });
									}
								}}
								onKeyDown={(e) => {
									if (e.key === "Enter") e.currentTarget.blur();
								}}
								placeholder="https://api.openai.com/v1"
								spellCheck={false}
								autoComplete="off"
								className="h-8 w-56 text-xs placeholder:text-muted-foreground/50"
							/>
						</SettingsRow>
						<SettingsRow
							label={t("agent.embedding.apiKey.label")}
							htmlFor="agent-embedding-api-key"
						>
							<Input
								id="agent-embedding-api-key"
								type="password"
								value={embDraft.apiKey}
								onChange={(e) =>
									setEmbDraft((prev) => ({ ...prev, apiKey: e.target.value }))
								}
								onFocus={(e) => {
									// Select the mask so the next keystroke replaces it entirely.
									if (isSecretMask(embDraft.apiKey)) {
										e.currentTarget.select();
									}
								}}
								onBlur={() => {
									const next = embDraft.apiKey.trim();
									// Unchanged mask → send as-is so the Host keeps the stored secret.
									if (next !== settings.embedding.apiKey) {
										commitEmbedding({ apiKey: next });
									}
								}}
								onKeyDown={(e) => {
									if (e.key === "Enter") e.currentTarget.blur();
								}}
								placeholder="sk-…"
								spellCheck={false}
								autoComplete="off"
								className="h-8 w-56 text-xs placeholder:text-muted-foreground/50"
							/>
						</SettingsRow>
						<SettingsRow
							label={t("agent.embedding.model.label")}
							htmlFor="agent-embedding-model"
						>
							<Input
								id="agent-embedding-model"
								value={embDraft.model}
								onChange={(e) =>
									setEmbDraft((prev) => ({ ...prev, model: e.target.value }))
								}
								onBlur={() => {
									const trimmed = embDraft.model.trim();
									if (trimmed !== settings.embedding.model) {
										commitEmbedding({ model: trimmed });
									}
								}}
								onKeyDown={(e) => {
									if (e.key === "Enter") e.currentTarget.blur();
								}}
								placeholder="text-embedding-3-small"
								spellCheck={false}
								autoComplete="off"
								className="h-8 w-56 text-xs placeholder:text-muted-foreground/50"
							/>
						</SettingsRow>
					</>
				) : null}
			</SettingsGroup>
			{isTauri() && isWindows() ? <LocalEmbeddingSettings /> : null}
		</>
	);
}

function LocalEmbeddingSettings() {
	const { t } = useTranslation("settings");
	const [model, setModel] = useState("");
	const [projector, setProjector] = useState("");
	const [gpu, setGpu] = useState(true);
	const [busy, setBusy] = useState(false);
	const [dim, setDim] = useState<number | null>(null);
	const [ready, setReady] = useState(false);
	useEffect(() => {
		let mounted = true;
		const read = () => {
			void callApi(() =>
				commands.configureLocalEmbedding("status", null, null, false),
			)
				.then((value) => {
					if (mounted) {
						setDim(value);
						setReady(true);
					}
				})
				.catch(() => {
					if (mounted) setReady(false);
				});
		};
		read();
		const interval = setInterval(read, 2000);
		return () => {
			mounted = false;
			clearInterval(interval);
		};
	}, []);
	const apply = async (action: "load" | "cancel" | "external") => {
		if (action === "load") setBusy(true);
		try {
			const value = await callApi(() =>
				commands.configureLocalEmbedding(
					action,
					model || null,
					projector || null,
					gpu,
				),
			);
			if (action !== "cancel") setDim(value);
		} catch (error) {
			notifyError(t("agent.embedding.local.failed"), {
				description: errorText(error),
			});
		} finally {
			if (action === "load") setBusy(false);
		}
	};
	return (
		<div className="mt-4">
			<SettingsSectionLabel>
				{t("agent.embedding.local.title")}
			</SettingsSectionLabel>
			<SettingsGroup>
				<SettingsRow
					label={t("agent.embedding.local.model")}
					htmlFor="local-embedding-model"
				>
					<Input
						id="local-embedding-model"
						data-ui-action="settings.embedding.local.model"
						value={model}
						onChange={(event) => setModel(event.target.value)}
						disabled={busy}
						spellCheck={false}
					/>
				</SettingsRow>
				<SettingsRow
					label={t("agent.embedding.local.projector")}
					htmlFor="local-embedding-projector"
				>
					<Input
						id="local-embedding-projector"
						data-ui-action="settings.embedding.local.projector"
						value={projector}
						onChange={(event) => setProjector(event.target.value)}
						disabled={busy}
						spellCheck={false}
					/>
				</SettingsRow>
				<SettingsRow
					label={t("agent.embedding.local.gpu")}
					htmlFor="local-embedding-gpu"
				>
					<input
						id="local-embedding-gpu"
						data-ui-action="settings.embedding.local.gpu"
						type="checkbox"
						checked={gpu}
						onChange={(event) => setGpu(event.target.checked)}
						disabled={busy}
					/>
				</SettingsRow>
				<SettingsRow label={t("agent.embedding.local.title")}>
					<div className="flex flex-wrap items-center gap-2">
						<span
							role="status"
							data-ui-action="settings.embedding.local.status"
							className="text-xs text-muted-foreground"
						>
							{busy
								? t("agent.embedding.local.loading")
								: dim
									? t("agent.embedding.local.ready", { dim })
									: ready
										? t("agent.embedding.local.external")
										: t("agent.embedding.local.unavailable")}
						</span>
						<Button
							size="sm"
							data-ui-action="settings.embedding.local.load"
							disabled={busy || !model.trim()}
							onClick={() => void apply("load")}
						>
							{t("agent.embedding.local.load")}
						</Button>
						{busy ? (
							<Button
								size="sm"
								variant="outline"
								data-ui-action="settings.embedding.local.cancel"
								onClick={() => void apply("cancel")}
							>
								{t("agent.embedding.local.cancel")}
							</Button>
						) : (
							<Button
								size="sm"
								variant="outline"
								data-ui-action="settings.embedding.local.external"
								onClick={() => void apply("external")}
							>
								{t("agent.embedding.local.useExternal")}
							</Button>
						)}
					</div>
				</SettingsRow>
			</SettingsGroup>
		</div>
	);
}
