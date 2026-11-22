import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import {
	Dialog,
	DialogContent,
	DialogDescription,
	DialogFooter,
	DialogHeader,
	DialogTitle,
} from "@/components/ui/dialog";
import { Textarea } from "@/components/ui/textarea";
import type { ImageRoute, OnlineMode, OnlineResult } from "@/lib/core/bindings";
import { copyTextToClipboard } from "@/lib/core/clipboard";
import { errorText } from "@/lib/core/error";
import { notifyError } from "@/lib/core/notify";
import { openExternalUrl } from "@/lib/core/open-external";
import { cancelOnline, runOnline, saveOnline } from "@/lib/plugins/online";

export function OnlinePluginDialog({
	mode,
	vault,
	imageRoute,
	onClose,
}: {
	mode: OnlineMode;
	vault: string;
	imageRoute: ImageRoute;
	onClose: () => void;
}) {
	const { t } = useTranslation("onlinePlugins");
	const provider = mode === "image" ? "image" : "search";
	const limit = {
		image: 4000,
		search: 128,
		fetch: 2048,
		research: 2000,
		deepResearch: 2000,
	}[mode];
	const [input, setInput] = useState("");
	const [busy, setBusy] = useState(false);
	const [saving, setSaving] = useState(false);
	const [result, setResult] = useState<OnlineResult | null>(null);
	const [saved, setSaved] = useState<string | null>(null);
	const job = useRef<string | null>(null);
	const prefix = `agent.plugin.${provider}`;
	useEffect(
		() => () => {
			const id = job.current;
			job.current = null;
			if (id) void cancelOnline(provider, id).catch(() => undefined);
		},
		[provider],
	);

	const fail = (error: unknown) =>
		notifyError(t("failed"), {
			description: t(`errors.${errorText(error)}`, {
				defaultValue: t("unknownError"),
			}),
		});
	const start = async () => {
		if (busy || saving || !input.trim()) return;
		const id = crypto.randomUUID();
		job.current = id;
		setBusy(true);
		setSaved(null);
		setResult(null);
		try {
			const answer = await runOnline(vault, mode, id, input);
			if (job.current === id) setResult(answer);
		} catch (error) {
			if (job.current === id) fail(error);
		} finally {
			if (job.current === id) setBusy(false);
		}
	};
	const cancel = async () => {
		const id = job.current;
		if (!id) return;
		try {
			await cancelOnline(provider, id);
		} catch (error) {
			fail(error);
		}
	};
	const save = async () => {
		const id = job.current;
		if (!id || saving || saved) return;
		setSaving(true);
		try {
			setSaved(await saveOnline(vault, id));
		} catch (error) {
			fail(error);
		} finally {
			setSaving(false);
		}
	};
	return (
		<Dialog
			open
			onOpenChange={(open) => {
				if (!open && !saving) onClose();
			}}
		>
			<DialogContent className="max-h-[85dvh] overflow-y-auto">
				<DialogHeader>
					<DialogTitle>{t(`mode.${mode}`)}</DialogTitle>
					<DialogDescription>
						{t(`cost.${mode === "image" ? imageRoute : mode}`)}
					</DialogDescription>
				</DialogHeader>
				<form
					className="space-y-3"
					onSubmit={(event) => {
						event.preventDefault();
						void start();
					}}
				>
					<Textarea
						rows={3}
						maxLength={limit}
						aria-label={t(`input.${mode}`)}
						placeholder={t(`input.${mode}`)}
						value={input}
						data-ui-action={`${prefix}.${mode}.input`}
						onChange={(event) => setInput(event.target.value)}
					/>
					<DialogFooter>
						{busy ? (
							<Button
								type="button"
								variant="ghost"
								data-ui-action={`${prefix}.cancel`}
								onClick={() => void cancel()}
							>
								{t("cancel")}
							</Button>
						) : null}
						<Button
							type="submit"
							data-ui-action={`${prefix}.run`}
							disabled={busy || saving || !input.trim()}
						>
							{t(busy ? "working" : "run")}
						</Button>
					</DialogFooter>
				</form>
				{result ? (
					<div className="min-w-0 space-y-2 text-sm">
						{result.image ? (
							<>
								<img
									src={`data:image/png;base64,${result.image}`}
									alt={t("preview")}
									className="mx-auto max-h-64 max-w-full rounded object-contain"
								/>
								{saved ? (
									<Button
										variant="ghost"
										data-ui-action="agent.plugin.image.copyPath"
										onClick={() =>
											void copyTextToClipboard(saved, {
												successMessage: t("copied"),
												errorMessage: t("failed"),
											})
										}
									>
										{t("copyPath")}
									</Button>
								) : (
									<Button
										type="button"
										disabled={saving}
										variant="outline"
										data-ui-action="agent.plugin.image.save"
										onClick={() => void save()}
									>
										{t("saveImage")}
									</Button>
								)}
								{saved ? (
									<p role="status" className="break-all text-muted-foreground">
										{saved}
									</p>
								) : null}
							</>
						) : null}
						{result.text ? (
							<p className="whitespace-pre-wrap break-words">{result.text}</p>
						) : null}
						{(mode === "research" || mode === "deepResearch") &&
						!result.searched ? (
							<p role="status" className="text-muted-foreground">
								{t("notSearched")}
							</p>
						) : null}
						{mode === "search" && !result.sources.length ? (
							<p role="status" className="text-muted-foreground">
								{t("empty")}
							</p>
						) : null}
						{result.sources.length ? (
							<ul className="space-y-2">
								{result.sources.map((source, index) => (
									<li key={source.url}>
										<a
											href={source.url}
											data-ui-action={`agent.plugin.search.source.${index + 1}`}
											className="break-words text-primary underline"
											onClick={(event) => {
												event.preventDefault();
												openExternalUrl(source.url);
											}}
										>
											{source.title}
										</a>
										{source.snippet ? (
											<p className="break-words text-muted-foreground">
												{source.snippet}
											</p>
										) : null}
									</li>
								))}
							</ul>
						) : null}
					</div>
				) : null}
			</DialogContent>
		</Dialog>
	);
}
