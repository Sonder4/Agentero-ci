/**
 * Above the composer while a writing review is open: the review copy the next
 * message edits, and the author's notes on changes that go with it.
 */

import { GitCompareArrows, Loader2, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import {
	reviewStore,
	selectReviewHunk,
	setProjectView,
	setReviewComment,
} from "@/lib/writing/review";

export function AgentReviewRow() {
	const { t } = useTranslation("sidebar");
	const task = useStore(reviewStore, (state) => state.task);
	const comments = useStore(reviewStore, (state) => state.comments);
	const pending = useStore(reviewStore, (state) => state.pendingTurn !== null);
	if (!task) return null;
	const notes = task.hunks.flatMap((hunk, index) => {
		const text = comments[hunk.id]?.trim();
		return text ? [{ hunk, number: index + 1, text }] : [];
	});
	return (
		<section
			aria-label={t("writing.review.notes")}
			className="mx-3 mb-1 shrink-0 overflow-hidden rounded-lg border border-border text-xs"
		>
			<button
				type="button"
				data-ui-action="agent.review.show"
				title={t("writing.review.chipHint")}
				onClick={() => setProjectView("changes")}
				className="flex w-full min-w-0 items-center gap-1.5 px-2.5 py-1.5 text-left text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50"
			>
				{pending ? (
					<Loader2
						className="size-3.5 shrink-0 animate-spin motion-reduce:animate-none"
						aria-hidden
					/>
				) : (
					<GitCompareArrows className="size-3.5 shrink-0" aria-hidden />
				)}
				<span className="min-w-0 flex-1 truncate">
					{t("writing.review.chip", { n: task.round })}
				</span>
				{notes.length ? (
					<span className="shrink-0">
						{t("writing.review.noteCount", { count: notes.length })}
					</span>
				) : null}
			</button>
			{notes.length ? (
				<ul className="max-h-40 divide-y divide-border overflow-y-auto border-t border-border">
					{notes.map(({ hunk, number, text }) => (
						<li key={hunk.id} className="flex items-start gap-2 px-2.5 py-1.5">
							<button
								type="button"
								data-ui-action={`agent.review.note.${hunk.id}`}
								onClick={() => {
									setProjectView("changes");
									selectReviewHunk(hunk.id);
								}}
								className="min-w-0 flex-1 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring/50"
							>
								<span className="text-muted-foreground">
									{t("writing.review.change", { n: number })}
								</span>
								<span className="ml-2 break-words">{text}</span>
							</button>
							<button
								type="button"
								aria-label={t("writing.review.removeNote")}
								title={t("writing.review.removeNote")}
								data-ui-action={`agent.review.removeNote.${hunk.id}`}
								onClick={() => setReviewComment(hunk.id, "")}
								className="shrink-0 rounded text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50"
							>
								<X className="size-3.5" aria-hidden />
							</button>
						</li>
					))}
				</ul>
			) : null}
		</section>
	);
}
