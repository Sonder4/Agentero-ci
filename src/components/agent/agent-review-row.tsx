/** Shows that the composer's turns go to an open writing review's work copy. */

import { GitCompareArrows, Loader2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { reviewStore, setReviewView } from "@/lib/writing/review";

export function AgentReviewRow() {
	const { t } = useTranslation("sidebar");
	const round = useStore(reviewStore, (state) => state.task?.round ?? null);
	const pending = useStore(reviewStore, (state) => state.pendingTurn !== null);
	if (round === null) return null;
	return (
		<button
			type="button"
			data-ui-action="agent.review.show"
			title={t("writing.review.chipHint")}
			onClick={() => setReviewView("review")}
			className="mx-3 mb-1 flex min-w-0 shrink-0 items-center gap-1.5 rounded-md border border-border px-2 py-1 text-left text-muted-foreground text-xs outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50"
		>
			{pending ? (
				<Loader2
					className="size-3.5 shrink-0 animate-spin motion-reduce:animate-none"
					aria-hidden
				/>
			) : (
				<GitCompareArrows className="size-3.5 shrink-0" aria-hidden />
			)}
			<span className="truncate">{t("writing.review.chip", { n: round })}</span>
		</button>
	);
}
