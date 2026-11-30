import { FileText, Search } from "lucide-react";
import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { PaperTitle } from "@/components/paper/paper-title";
import { Input } from "@/components/ui/input";
import { Shimmer } from "@/components/ui/shimmer";
import { cn } from "@/lib/core/utils";
import type { PaperMetadata } from "@/lib/paper/types";

/**
 * Paper list styled after the desktop library table: a slim filter row, then
 * dense rows (file icon, 14px title, 12px muted byline) with hairline dividers.
 */
export function MobileLibraryPage({
	papers,
	loading,
	error = null,
	vaultName,
	onRetry,
	selected,
	onSelect,
	query,
	onQueryChange,
}: {
	papers: PaperMetadata[];
	loading: boolean;
	/** Last `paper_list` failure; shown instead of the empty state. */
	error?: string | null;
	/** Vault the desktop host serves, so an empty list names which one. */
	vaultName?: string;
	onRetry?: () => void;
	selected: PaperMetadata | null;
	onSelect: (paper: PaperMetadata) => void;
	query: string;
	onQueryChange: (query: string) => void;
}) {
	const { t } = useTranslation("mobile");
	const filtered = useMemo(() => {
		const normalized = query.trim().toLowerCase();
		if (!normalized) return papers;
		return papers.filter((paper) =>
			`${paper.title} ${paper.authors.join(" ")}`
				.toLowerCase()
				.includes(normalized),
		);
	}, [papers, query]);

	return (
		<section className="flex h-full min-h-0 select-none flex-col">
			<div className="flex shrink-0 items-center gap-2 border-b px-2 py-1.5">
				<div className="relative min-w-0 flex-1">
					<Search className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground" />
					<Input
						value={query}
						onChange={(event) => onQueryChange(event.target.value)}
						placeholder={t("library.search")}
						aria-label={t("library.search")}
						className="h-9 w-full rounded-md border-transparent bg-muted/60 pl-8 shadow-none focus-visible:border-border"
					/>
				</div>
				<span className="shrink-0 px-1 text-muted-foreground text-xs tabular-nums">
					{filtered.length}
				</span>
			</div>
			{error ? (
				<div
					role="alert"
					className="flex shrink-0 items-start gap-2 border-b border-destructive/30 bg-destructive/10 px-3 py-2 text-destructive text-xs"
				>
					<span className="min-w-0 flex-1 break-words">
						{t("library.error", { message: error })}
					</span>
					{onRetry ? (
						<button
							type="button"
							onClick={onRetry}
							className="shrink-0 rounded px-1.5 font-medium underline-offset-2 outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring"
						>
							{t("library.retry")}
						</button>
					) : null}
				</div>
			) : null}
			<div className="agentero-scroll min-h-0 flex-1">
				{loading && papers.length === 0 && !error ? (
					<div className="grid h-full place-items-center px-6">
						<Shimmer className="text-sm">{t("library.loading")}</Shimmer>
					</div>
				) : filtered.length === 0 ? (
					<div className="grid h-full place-items-center px-6 text-center text-muted-foreground text-sm">
						<div>
							<p>{t("library.empty")}</p>
							{!error && !query.trim() && vaultName ? (
								<p className="mt-1 text-xs">
									{t("library.emptyVault", { vault: vaultName })}
								</p>
							) : null}
						</div>
					</div>
				) : (
					<ul className="divide-y divide-border/60">
						{filtered.map((paper) => (
							<li key={paper.path ?? paper.id}>
								<button
									type="button"
									onClick={() => onSelect(paper)}
									className={cn(
										"flex w-full items-start gap-2.5 px-3 py-2.5 text-left outline-none transition-colors active:bg-muted/70 focus-visible:bg-muted/60",
										selected?.id === paper.id && "bg-muted/60",
									)}
								>
									<FileText className="mt-0.5 size-4 shrink-0 text-muted-foreground" />
									<span className="min-w-0 flex-1">
										<span className="line-clamp-2 block font-medium text-sm leading-5">
											<PaperTitle text={paper.title} />
										</span>
										<span className="mt-0.5 block truncate text-muted-foreground text-xs leading-4">
											{paper.authors.join(", ")}
											{paper.year ? ` · ${paper.year}` : ""}
										</span>
									</span>
								</button>
							</li>
						))}
					</ul>
				)}
			</div>
		</section>
	);
}
