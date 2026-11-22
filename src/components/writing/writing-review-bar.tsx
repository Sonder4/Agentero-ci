/** Panel toolbar while the review's Changes view is shown. */

import { Check, ChevronDown, ChevronUp, Loader2, X } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { Button } from "@/components/ui/button";
import {
	Popover,
	PopoverContent,
	PopoverTrigger,
} from "@/components/ui/popover";
import {
	applyWritingReview,
	cancelWritingReview,
	decideAllReviewHunks,
	reviewStore,
	selectReviewHunk,
} from "@/lib/writing/review";

export function WritingReviewBar() {
	const { t } = useTranslation("sidebar");
	const task = useStore(reviewStore, (state) => state.task);
	const pending = useStore(reviewStore, (state) => state.pendingTurn !== null);
	const selected = useStore(reviewStore, (state) => state.selectedHunkId);
	const [confirm, setConfirm] = useState(false);
	if (!task) return null;
	const total = task.hunks.length;
	const accepted = task.hunks.filter(
		(hunk) => hunk.decision === "accepted",
	).length;
	const index = task.hunks.findIndex((hunk) => hunk.id === selected);
	const step = (delta: number) => {
		if (!total) return;
		const next =
			index < 0
				? delta > 0
					? 0
					: total - 1
				: Math.min(total - 1, Math.max(0, index + delta));
		const hunk = task.hunks[next];
		if (hunk) selectReviewHunk(hunk.id);
	};
	return (
		<div className="flex h-full min-w-0 flex-1 items-center gap-1 overflow-hidden pr-2 pl-1">
			<span className="shrink-0 text-muted-foreground text-xs tabular-nums">
				{t("writing.review.meter", { round: task.round, accepted, total })}
			</span>
			{pending ? (
				<Loader2
					className="size-3.5 shrink-0 animate-spin text-muted-foreground motion-reduce:animate-none"
					aria-label={t("writing.review.waiting")}
				/>
			) : null}
			<span className="min-w-0 flex-1" />
			<Button
				type="button"
				variant="ghost"
				size="icon-sm"
				aria-label={t("writing.review.previousHunk")}
				title={t("writing.review.previousHunk")}
				data-ui-action="writing.review.previousHunk"
				disabled={!total}
				onClick={() => step(-1)}
			>
				<ChevronUp aria-hidden />
			</Button>
			<Button
				type="button"
				variant="ghost"
				size="icon-sm"
				aria-label={t("writing.review.nextHunk")}
				title={t("writing.review.nextHunk")}
				data-ui-action="writing.review.nextHunk"
				disabled={!total}
				onClick={() => step(1)}
			>
				<ChevronDown aria-hidden />
			</Button>
			<Button
				type="button"
				variant="ghost"
				size="sm"
				data-ui-action="writing.review.acceptAll"
				disabled={pending || !total || accepted === total}
				onClick={() => void decideAllReviewHunks("accepted")}
			>
				<Check className="text-emerald-600" aria-hidden />
				{t("writing.review.acceptAll")}
			</Button>
			<Button
				type="button"
				variant="ghost"
				size="sm"
				data-ui-action="writing.review.rejectAll"
				disabled={pending || !total}
				onClick={() => void decideAllReviewHunks("rejected")}
			>
				<X className="text-destructive" aria-hidden />
				{t("writing.review.rejectAll")}
			</Button>
			<Popover open={confirm} onOpenChange={setConfirm}>
				<PopoverTrigger asChild>
					<Button
						type="button"
						size="sm"
						data-ui-action="writing.review.apply"
						disabled={pending || accepted === 0}
					>
						{t("writing.review.apply", { count: accepted })}
					</Button>
				</PopoverTrigger>
				<PopoverContent align="end" className="w-64 text-sm">
					<p>{t("writing.review.applyConfirm", { count: accepted })}</p>
					<div className="mt-3 flex justify-end gap-2">
						<Button
							type="button"
							variant="ghost"
							size="sm"
							data-ui-action="writing.review.apply.dismiss"
							onClick={() => setConfirm(false)}
						>
							{t("writing.review.dismiss")}
						</Button>
						<Button
							type="button"
							size="sm"
							data-ui-action="writing.review.apply.confirm"
							onClick={() => {
								setConfirm(false);
								void applyWritingReview();
							}}
						>
							{t("writing.review.applyAction")}
						</Button>
					</div>
				</PopoverContent>
			</Popover>
			<Button
				type="button"
				variant="ghost"
				size="icon-sm"
				aria-label={t("writing.review.cancel")}
				title={t("writing.review.cancel")}
				data-ui-action="writing.review.cancel"
				onClick={() => void cancelWritingReview()}
			>
				<X aria-hidden />
			</Button>
		</div>
	);
}
