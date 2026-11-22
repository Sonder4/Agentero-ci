/**
 * The review's Changes view, after Papilot: one card per change with its
 * place in the paper, the typeset band before and after, the LaTeX with word
 * changes marked, and a note that goes to the Agent with the next message.
 * `WritingReviewBar` is the panel toolbar while Changes is shown.
 */

import { diffWordsWithSpace } from "diff";
import {
	Check,
	ChevronDown,
	ChevronUp,
	Code2,
	Hammer,
	Loader2,
	MessageSquare,
	X,
} from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { Button } from "@/components/ui/button";
import {
	Popover,
	PopoverContent,
	PopoverTrigger,
} from "@/components/ui/popover";
import { Skeleton } from "@/components/ui/skeleton";
import { Textarea } from "@/components/ui/textarea";
import type { ReviewHunk, ReviewSnapshot } from "@/lib/core/bindings";
import { joinPath } from "@/lib/core/path";
import { cn } from "@/lib/core/utils";
import {
	applyWritingReview,
	cancelWritingReview,
	decideAllReviewHunks,
	decideReviewHunk,
	draftReviewFix,
	type ReviewSide,
	reviewCopyDir,
	reviewHunkPlace,
	reviewPdfPath,
	reviewStore,
	selectReviewHunk,
	setReviewComment,
} from "@/lib/writing/review";
import { type ReviewStrip, reviewStrip } from "@/lib/writing/review-strips";

function lineCount(text: string): number {
	return text ? text.replace(/\n$/, "").split("\n").length : 0;
}

/** Panel toolbar while the Changes view is shown. */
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

/** Main area of the Changes view. */
export function WritingReviewChanges() {
	const { t } = useTranslation("sidebar");
	const task = useStore(reviewStore, (state) => state.task);
	const pending = useStore(reviewStore, (state) => state.pendingTurn !== null);
	const workBuild = useStore(reviewStore, (state) => state.builds.work);
	const selected = useStore(reviewStore, (state) => state.selectedHunkId);
	if (!task) return null;
	return (
		<div className="h-full min-h-0 overflow-y-auto bg-muted/40">
			<div className="mx-auto flex max-w-[52rem] flex-col gap-3 px-4 py-4">
				{workBuild === "failed" ? (
					<div
						role="alert"
						className="flex items-center gap-2 rounded-lg border border-destructive/40 bg-background px-3 py-2 text-sm"
					>
						<span className="min-w-0 flex-1 text-destructive">
							{t("writing.review.buildFailed")}
						</span>
						<Button
							type="button"
							variant="outline"
							size="sm"
							data-ui-action="writing.review.retry"
							disabled={pending}
							onClick={draftReviewFix}
						>
							<Hammer aria-hidden />
							{t("writing.review.fix")}
						</Button>
					</div>
				) : null}
				{task.hunks.length === 0 ? (
					<div className="flex flex-col items-center gap-2 py-16 text-center text-muted-foreground text-sm">
						{pending ? (
							<Loader2
								className="size-5 animate-spin motion-reduce:animate-none"
								aria-hidden
							/>
						) : null}
						<p>
							{pending
								? t("writing.review.waiting")
								: t("writing.review.empty")}
						</p>
					</div>
				) : (
					task.hunks.map((hunk, index) => (
						<ReviewCard
							key={hunk.id}
							task={task}
							hunk={hunk}
							number={index + 1}
							selected={hunk.id === selected}
							pending={pending}
						/>
					))
				)}
			</div>
		</div>
	);
}

function ReviewCard({
	task,
	hunk,
	number,
	selected,
	pending,
}: {
	task: ReviewSnapshot;
	hunk: ReviewHunk;
	number: number;
	selected: boolean;
	pending: boolean;
}) {
	const { t } = useTranslation("sidebar");
	const comment = useStore(
		reviewStore,
		(state) => state.comments[hunk.id] ?? "",
	);
	const [source, setSource] = useState(false);
	const [noting, setNoting] = useState(false);
	const card = useRef<HTMLElement>(null);
	useEffect(() => {
		if (selected)
			card.current?.scrollIntoView({ block: "nearest", behavior: "smooth" });
	}, [selected]);
	const decide = (decision: "accepted" | "rejected") =>
		void decideReviewHunk(
			hunk.id,
			hunk.decision === decision ? "pending" : decision,
		);
	return (
		<article
			ref={card}
			aria-label={t("writing.review.change", { n: number })}
			className={cn(
				"overflow-hidden rounded-lg border bg-background shadow-xs",
				selected ? "border-ring" : "border-border",
				hunk.decision === "rejected" && "opacity-60",
			)}
		>
			<header className="flex h-9 items-center gap-1 border-b border-border pr-1 pl-1">
				<button
					type="button"
					data-ui-action={`writing.review.select.${hunk.id}`}
					aria-pressed={selected}
					onClick={() => selectReviewHunk(selected ? null : hunk.id)}
					className="flex min-w-0 flex-1 items-center gap-2 rounded-md px-2 py-1 text-left text-xs outline-none focus-visible:ring-2 focus-visible:ring-ring/50"
				>
					<span className="shrink-0 font-medium">
						{t("writing.review.change", { n: number })}
					</span>
					<span className="min-w-0 truncate text-muted-foreground">
						{reviewHunkPlace(hunk)}
					</span>
					{hunk.created ? (
						<span className="shrink-0 rounded bg-muted px-1.5 text-[11px] text-muted-foreground">
							{t("writing.review.created")}
						</span>
					) : null}
				</button>
				<DecisionButton
					action="writing.review.accept"
					label={t("writing.review.accept")}
					active={hunk.decision === "accepted"}
					disabled={pending}
					onClick={() => decide("accepted")}
					className="text-emerald-600 hover:bg-emerald-500/10 aria-pressed:bg-emerald-500/15"
				>
					<Check aria-hidden />
				</DecisionButton>
				<DecisionButton
					action="writing.review.reject"
					label={t("writing.review.reject")}
					active={hunk.decision === "rejected"}
					disabled={pending}
					onClick={() => decide("rejected")}
					className="text-destructive hover:bg-destructive/10 aria-pressed:bg-destructive/15"
				>
					<X aria-hidden />
				</DecisionButton>
				<DecisionButton
					action="writing.review.comment"
					label={t("writing.review.comment")}
					active={noting || Boolean(comment)}
					onClick={() => setNoting((open) => !open)}
					className="text-primary hover:bg-primary/10 aria-pressed:bg-primary/15"
				>
					<MessageSquare aria-hidden />
				</DecisionButton>
				<DecisionButton
					action="writing.review.source"
					label={t("writing.review.source")}
					active={source}
					onClick={() => setSource((open) => !open)}
					className="text-muted-foreground hover:bg-muted aria-pressed:bg-muted"
				>
					<Code2 aria-hidden />
				</DecisionButton>
			</header>
			<div className="flex flex-col gap-2 p-3">
				<StripRow
					label={t("writing.review.before")}
					task={task}
					hunk={hunk}
					side="base"
				/>
				<StripRow
					label={t("writing.review.after")}
					task={task}
					hunk={hunk}
					side="work"
				/>
			</div>
			{source ? <SourceDiff hunk={hunk} /> : null}
			{noting || comment ? (
				<div className="border-t border-border px-3 py-2">
					<Textarea
						value={comment}
						rows={2}
						autoFocus={noting && !comment}
						aria-label={t("writing.review.comment")}
						placeholder={t("writing.review.commentHint")}
						data-ui-action="writing.review.note"
						className="min-h-0 resize-none text-sm"
						onChange={(event) => setReviewComment(hunk.id, event.target.value)}
					/>
				</div>
			) : null}
		</article>
	);
}

function DecisionButton({
	action,
	label,
	active,
	disabled,
	onClick,
	className,
	children,
}: {
	action: string;
	label: string;
	active: boolean;
	disabled?: boolean;
	onClick: () => void;
	className: string;
	children: ReactNode;
}) {
	return (
		<Button
			type="button"
			variant="ghost"
			size="icon-sm"
			aria-label={label}
			title={label}
			aria-pressed={active}
			data-ui-action={action}
			disabled={disabled}
			onClick={onClick}
			className={cn("shrink-0", className)}
		>
			{children}
		</Button>
	);
}

function StripRow({
	label,
	task,
	hunk,
	side,
}: {
	label: string;
	task: ReviewSnapshot;
	hunk: ReviewHunk;
	side: ReviewSide;
}) {
	const { t } = useTranslation("sidebar");
	const build = useStore(reviewStore, (state) => state.builds[side]);
	const revision = useStore(reviewStore, (state) => state.revisions[side]);
	const absent = side === "base" && hunk.created;
	const text = side === "base" ? hunk.before : hunk.after;
	const start = Math.max(
		1,
		side === "base" ? hunk.beforeStart : hunk.afterStart,
	);
	const last = start + Math.max(0, lineCount(text) - 1);
	const pdfPath = revision > 0 ? reviewPdfPath(task, side) : null;
	const sourcePath = joinPath(reviewCopyDir(task, side), hunk.path);
	const [strip, setStrip] = useState<ReviewStrip | null | "loading">("loading");
	useEffect(() => {
		if (absent || !pdfPath) return;
		let cancelled = false;
		setStrip("loading");
		void reviewStrip({
			pdfPath,
			revision: String(revision),
			sourcePath,
			first: start,
			last,
		}).then((result) => {
			if (!cancelled) setStrip(result);
		});
		return () => {
			cancelled = true;
		};
	}, [absent, pdfPath, revision, sourcePath, start, last]);
	let body: ReactNode;
	if (absent) body = <StripNote text={t("writing.review.noBefore")} />;
	else if (!pdfPath && build === "failed")
		body = <StripNote text={t("writing.review.buildFailed")} />;
	else if (!pdfPath || build === "running" || strip === "loading")
		body = <Skeleton className="h-16 w-full" />;
	else if (!strip) body = <StripNote text={t("writing.review.noPlace")} />;
	else
		body = (
			<img
				src={strip.url}
				alt={t("writing.review.stripAlt", { label, page: strip.page })}
				style={{ aspectRatio: strip.aspect }}
				className="w-full rounded-sm border border-border bg-white"
			/>
		);
	return (
		<div className="flex flex-col gap-1">
			<div className="flex items-center gap-2 text-[11px] text-muted-foreground">
				<span
					className={cn(
						"font-medium",
						side === "base" ? "text-destructive" : "text-emerald-600",
					)}
				>
					{label}
				</span>
				{strip && strip !== "loading" && !absent ? (
					<span>{t("writing.review.page", { page: strip.page })}</span>
				) : null}
			</div>
			{body}
		</div>
	);
}

function StripNote({ text }: { text: string }) {
	return (
		<p className="rounded-sm border border-dashed border-border px-3 py-3 text-center text-muted-foreground text-xs">
			{text}
		</p>
	);
}

/** The hunk's LaTeX, with removed words struck and added words marked. */
function SourceDiff({ hunk }: { hunk: ReviewHunk }) {
	const parts = diffWordsWithSpace(hunk.before, hunk.after);
	let offset = 0;
	return (
		<div className="border-t border-border px-3 py-2">
			<p className="mb-1 text-[11px] text-muted-foreground">
				{hunk.path}:{Math.max(1, hunk.afterStart)}
			</p>
			<pre className="whitespace-pre-wrap break-words font-mono text-xs leading-relaxed">
				{parts.map((part) => {
					offset += part.value.length;
					return (
						<span
							key={`${offset}:${part.added ? "a" : part.removed ? "r" : "s"}`}
							className={cn(
								part.removed &&
									"bg-destructive/10 text-destructive line-through decoration-destructive/50",
								part.added &&
									"bg-emerald-500/15 text-emerald-700 dark:text-emerald-400",
							)}
						>
							{part.value}
						</span>
					);
				})}
			</pre>
		</div>
	);
}
