import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { commands } from "@/lib/core/bindings";
import { errorCode, errorText } from "@/lib/core/error";
import { callApi } from "@/lib/core/ipc";
import { logger } from "@/lib/core/logger";
import { notifyError } from "@/lib/core/notify";
import { openVaultRel } from "@/lib/workspace/actions";

type Hit = { path: string; line: number; ordinal: number; score: number };

function isHit(value: unknown): value is Hit {
	return (
		value !== null &&
		typeof value === "object" &&
		"path" in value &&
		typeof value.path === "string" &&
		"line" in value &&
		Number.isInteger(value.line) &&
		"ordinal" in value &&
		Number.isInteger(value.ordinal) &&
		"score" in value &&
		Number.isFinite(value.score)
	);
}

type Status = { documents: number; fragments: number };
type Rebuild = {
	indexed: number;
	reused: number;
	skipped: number;
	failed: number;
	fragments: number;
	nextOffset: number;
	hasMore: boolean;
	dimension: number;
};

export function LibrarySemanticSearch({
	vaultPath,
	prefix,
}: {
	vaultPath: string;
	prefix: string;
}) {
	const { t } = useTranslation("sidebar");
	const [open, setOpen] = useState(false);
	const [query, setQuery] = useState("");
	const [hits, setHits] = useState<Hit[] | null>(null);
	const [report, setReport] = useState<Rebuild | null>(null);
	const [status, setStatus] = useState<Status | null>(null);
	const [busy, setBusy] = useState<"query" | "rebuild" | null>(null);
	const [stopping, setStopping] = useState(false);
	useEffect(() => {
		if (hits)
			logger.info("library.semantic.query", {
				stage: "committed",
				hits: hits.length,
			});
	}, [hits]);
	const refreshStatus = async () => {
		try {
			const value = await callApi(() =>
				commands.paperSemantic(vaultPath, "status", "", 0, 0),
			);
			setStatus(value as Status);
		} catch (error) {
			notifyError(t("paperSemantic.error"), { description: errorText(error) });
		}
	};
	const run = async (action: "query" | "rebuild" | "cancel") => {
		if (action === "cancel") setStopping(true);
		else setBusy(action);
		if (action === "query")
			logger.info("library.semantic.query", { stage: "submitted" });
		try {
			const result = await callApi(() =>
				commands.paperSemantic(
					vaultPath,
					action,
					action === "query" ? query : prefix,
					action === "rebuild" && report?.hasMore ? report.nextOffset : 0,
					10,
				),
			);
			if (action === "query") {
				if (!Array.isArray(result) || !result.every(isHit)) {
					logger.warn("library.semantic.query", { stage: "invalid-response" });
					notifyError(t("paperSemantic.error"));
					return;
				}
				logger.info("library.semantic.query", {
					stage: "received",
					hits: result.length,
				});
				setHits(result);
			}
			if (action === "rebuild") {
				setReport(result as Rebuild);
				setHits(null);
				void refreshStatus();
			}
		} catch (error) {
			if (action === "query")
				logger.warn("library.semantic.query", { stage: "failed" });
			if (
				action === "rebuild" &&
				errorCode(error) === "paper_semantic_cancelled"
			)
				return;
			notifyError(t("paperSemantic.error"), { description: errorText(error) });
		} finally {
			if (action === "cancel") setStopping(false);
			else setBusy(null);
		}
	};
	return (
		<div className="border-b px-3 py-1">
			<Button
				type="button"
				variant="ghost"
				size="sm"
				aria-expanded={open}
				data-ui-action="library.semantic.toggle"
				onClick={() => {
					setOpen(!open);
					if (!open) void refreshStatus();
				}}
			>
				{t("paperSemantic.title")}
			</Button>
			{open && (
				<div className="space-y-2 pb-2">
					<form
						className="flex flex-wrap gap-2"
						onSubmit={(event) => {
							event.preventDefault();
							if (query.trim() && !busy) void run("query");
						}}
					>
						<Input
							className="w-auto min-w-32 flex-1"
							aria-label={t("paperSemantic.query")}
							data-ui-action="library.semantic.query"
							value={query}
							maxLength={850}
							onChange={(event) => setQuery(event.target.value)}
						/>
						<Button
							type="submit"
							size="sm"
							disabled={!!busy || !query.trim()}
							data-ui-action="library.semantic.search"
						>
							{t("paperSemantic.search")}
						</Button>
						{busy === "rebuild" ? (
							<Button
								type="button"
								size="sm"
								variant="outline"
								disabled={stopping}
								data-ui-action="library.semantic.cancel"
								onClick={() => void run("cancel")}
							>
								{t("paperSemantic.stop")}
							</Button>
						) : (
							<Button
								type="button"
								size="sm"
								variant="outline"
								disabled={!!busy}
								data-ui-action="library.semantic.rebuild"
								onClick={() => void run("rebuild")}
							>
								{t(
									report?.hasMore
										? "paperSemantic.next"
										: "paperSemantic.rebuild",
								)}
							</Button>
						)}
					</form>
					<div role="status" className="text-xs text-muted-foreground">
						{status && <p>{t("paperSemantic.status", status)}</p>}
						{busy
							? t("paperSemantic.running")
							: report
								? t("paperSemantic.report", { ...report })
								: null}
					</div>
					{hits?.length === 0 && (
						<p role="status" className="text-sm">
							{t("paperSemantic.empty")}
						</p>
					)}
					{hits && hits.length > 0 && (
						<ul className="max-h-48 overflow-auto text-sm">
							{hits.map((hit, rank) => (
								<li key={`${hit.path}:${hit.ordinal}`}>
									<Button
										type="button"
										variant="link"
										className="h-auto max-w-full whitespace-normal text-left"
										data-ui-action={`library.semantic.result.${rank + 1}`}
										onClick={() => openVaultRel(hit.path)}
									>
										{t("paperSemantic.hit", {
											path: hit.path,
											line: hit.line,
											score: hit.score.toFixed(3),
										})}
									</Button>
								</li>
							))}
						</ul>
					)}
				</div>
			)}
		</div>
	);
}
