/**
 * Review pane of a writing project: the Agent's line hunks on top, the PDFs
 * of the base and work copies below. Only the selected hunk shows its
 * actions, so every control keeps one stable `data-ui-action`.
 */

import {
	Check,
	ChevronDown,
	ChevronUp,
	FileText,
	Hammer,
	Loader2,
	LocateFixed,
	MessageSquareText,
	X,
} from "lucide-react";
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
	ResizableGroup,
	ResizableHandle,
	ResizablePanel,
} from "@/components/ui/resizable";
import { Textarea } from "@/components/ui/textarea";
import type { ReviewHunk } from "@/lib/core/bindings";
import { notifyError } from "@/lib/core/notify";
import { cn } from "@/lib/core/utils";
import {
	applyWritingReview,
	cancelWritingReview,
	decideReviewHunk,
	draftReviewFeedback,
	draftReviewFix,
	locateReviewHunk,
	type ReviewBuild,
	reviewRoot,
	reviewStore,
	selectReviewHunk,
	setReviewComment,
	setReviewView,
} from "@/lib/writing/review";
import { ProjectPdf } from "./writing-desk";

export function WritingChangeReview({
	vaultPath,
	active,
	panelId,
}: {
	vaultPath: string;
	active: boolean;
	panelId: string;
}) {
	const { t } = useTranslation("sidebar");
	const task = useStore(reviewStore, (state) => state.task);
	if (!task) return null;
	return (
		<div className="flex h-full min-h-0 flex-col">
			<ReviewHeader />
			<ResizableGroup orientation="vertical" className="min-h-0 flex-1">
				<ResizablePanel
					id="review-hunks"
					defaultSize="40"
					minSize="15"
					className="flex min-h-0 flex-col"
				>
					<HunkList />
				</ResizablePanel>
				<ResizableHandle />
				<ResizablePanel id="review-pdfs" defaultSize="60" minSize="20">
					<ResizableGroup orientation="horizontal" className="h-full min-h-0">
						{(["base", "work"] as const).map((side, index) => (
							<ReviewPdfColumn
								key={side}
								side={side}
								order={index}
								label={t(
									side === "base"
										? "writing.review.before"
										: "writing.review.after",
								)}
							>
								<ProjectPdf
									key={reviewRoot(task, side)}
									rootFile={reviewRoot(task, side)}
									vaultPath={vaultPath}
									livePreview={false}
									active={active}
									instanceId={`${panelId}:review-${side}`}
									syncTexScope="review"
								/>
							</ReviewPdfColumn>
						))}
					</ResizableGroup>
				</ResizablePanel>
			</ResizableGroup>
		</div>
	);
}

function ReviewPdfColumn({
	side,
	order,
	label,
	children,
}: {
	side: "base" | "work";
	order: number;
	label: string;
	children: React.ReactNode;
}) {
	const build = useStore(reviewStore, (state) => state.builds[side]);
	return (
		<>
			{order > 0 ? <ResizableHandle /> : null}
			<ResizablePanel
				id={`review-pdf-${side}`}
				defaultSize="50"
				minSize="20"
				className="flex min-h-0 min-w-0 flex-col"
			>
				<div className="flex h-7 shrink-0 items-center gap-1.5 border-b border-border px-2 text-muted-foreground text-xs">
					<span className="truncate">{label}</span>
					<BuildMark build={build} />
				</div>
				<div className="min-h-0 flex-1">{children}</div>
			</ResizablePanel>
		</>
	);
}

function BuildMark({ build }: { build: ReviewBuild }) {
	const { t } = useTranslation("sidebar");
	if (build === "running")
		return (
			<Loader2
				className="size-3 animate-spin motion-reduce:animate-none"
				aria-label={t("writing.compiling")}
			/>
		);
	if (build === "failed")
		return (
			<span role="status" className="text-destructive">
				{t("writing.review.buildFailed")}
			</span>
		);
	return null;
}

function ReviewHeader() {
	const { t } = useTranslation("sidebar");
	const task = useStore(reviewStore, (state) => state.task);
	const pending = useStore(reviewStore, (state) => state.pendingTurn !== null);
	const workBuild = useStore(reviewStore, (state) => state.builds.work);
	const selected = useStore(reviewStore, (state) => state.selectedHunkId);
	const [confirm, setConfirm] = useState(false);
	if (!task) return null;
	const accepted = task.hunks.filter(
		(hunk) => hunk.decision === "accepted",
	).length;
	const index = task.hunks.findIndex((hunk) => hunk.id === selected);
	const step = (delta: number) => {
		if (!task.hunks.length) return;
		const next =
			index < 0
				? delta > 0
					? 0
					: task.hunks.length - 1
				: (index + delta + task.hunks.length) % task.hunks.length;
		const hunk = task.hunks[next];
		if (hunk) selectReviewHunk(hunk.id);
	};
	return (
		<div className="flex h-9 shrink-0 items-center gap-1 border-b border-border bg-muted/70 px-2">
			<Button
				type="button"
				variant="ghost"
				size="icon-sm"
				aria-label={t("writing.review.preview")}
				title={t("writing.review.preview")}
				data-ui-action="writing.review.toggle"
				onClick={() => setReviewView("preview")}
			>
				<FileText aria-hidden />
			</Button>
			<span className="shrink-0 font-medium text-xs">
				{t("writing.review.round", { n: task.round })}
			</span>
			{pending ? (
				<span
					role="status"
					className="flex min-w-0 items-center gap-1 text-muted-foreground text-xs"
				>
					<Loader2
						className="size-3 shrink-0 animate-spin motion-reduce:animate-none"
						aria-hidden
					/>
					<span className="truncate">{t("writing.review.waiting")}</span>
				</span>
			) : null}
			<span className="min-w-0 flex-1" />
			<Button
				type="button"
				variant="ghost"
				size="icon-sm"
				aria-label={t("writing.review.previousHunk")}
				title={t("writing.review.previousHunk")}
				data-ui-action="writing.review.previousHunk"
				disabled={!task.hunks.length}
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
				disabled={!task.hunks.length}
				onClick={() => step(1)}
			>
				<ChevronDown aria-hidden />
			</Button>
			{workBuild === "failed" ? (
				<Button
					type="button"
					variant="ghost"
					size="sm"
					data-ui-action="writing.review.retry"
					disabled={pending}
					onClick={draftReviewFix}
				>
					<Hammer aria-hidden />
					{t("writing.review.fix")}
				</Button>
			) : null}
			<Button
				type="button"
				variant="ghost"
				size="icon-sm"
				aria-label={t("writing.review.sendFeedback")}
				title={t("writing.review.sendFeedback")}
				data-ui-action="writing.review.sendFeedback"
				disabled={pending || !task.hunks.length}
				onClick={() => {
					if (!draftReviewFeedback())
						notifyError(t("writing.review.noFeedback"));
				}}
			>
				<MessageSquareText aria-hidden />
			</Button>
			<Popover open={confirm} onOpenChange={setConfirm}>
				<PopoverTrigger asChild>
					<Button
						type="button"
						size="sm"
						data-ui-action="writing.review.apply"
						disabled={pending || accepted === 0}
					>
						<Check aria-hidden />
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

function HunkList() {
	const { t } = useTranslation("sidebar");
	const task = useStore(reviewStore, (state) => state.task);
	const pending = useStore(reviewStore, (state) => state.pendingTurn !== null);
	const selected = useStore(reviewStore, (state) => state.selectedHunkId);
	if (!task) return null;
	if (!task.hunks.length)
		return (
			<p className="px-3 py-4 text-center text-muted-foreground text-sm">
				{pending ? t("writing.review.waiting") : t("writing.review.empty")}
			</p>
		);
	return (
		<ul className="min-h-0 flex-1 divide-y divide-border overflow-y-auto">
			{task.hunks.map((hunk) => (
				<HunkItem key={hunk.id} hunk={hunk} selected={hunk.id === selected} />
			))}
		</ul>
	);
}

function HunkItem({ hunk, selected }: { hunk: ReviewHunk; selected: boolean }) {
	const { t } = useTranslation("sidebar");
	const comment = useStore(
		reviewStore,
		(state) => state.comments[hunk.id] ?? "",
	);
	return (
		<li className={cn("text-xs", selected && "bg-accent/40")}>
			<button
				type="button"
				data-ui-action={`writing.review.select.${hunk.id}`}
				aria-pressed={selected}
				className="flex w-full min-w-0 items-center gap-2 px-3 pt-2 pb-1 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring/50"
				onClick={() => selectReviewHunk(selected ? null : hunk.id)}
			>
				<span className="min-w-0 flex-1 truncate font-mono">
					{hunk.path}:{hunk.afterStart}
				</span>
				{hunk.created ? (
					<span className="shrink-0 text-muted-foreground">
						{t("writing.review.created")}
					</span>
				) : null}
				{hunk.decision === "accepted" ? (
					<Check
						className="size-3.5 shrink-0 text-emerald-600"
						aria-label={t("writing.review.accept")}
					/>
				) : hunk.decision === "rejected" ? (
					<X
						className="size-3.5 shrink-0 text-destructive"
						aria-label={t("writing.review.reject")}
					/>
				) : null}
			</button>
			<div className="px-3 pb-2 font-mono">
				{hunk.before ? (
					<pre className="whitespace-pre-wrap break-words bg-destructive/10 px-1.5 py-0.5 text-foreground/80 line-through decoration-destructive/40">
						{hunk.before}
					</pre>
				) : null}
				{hunk.after ? (
					<pre className="whitespace-pre-wrap break-words bg-emerald-500/10 px-1.5 py-0.5">
						{hunk.after}
					</pre>
				) : null}
			</div>
			{selected ? <HunkActions hunk={hunk} comment={comment} /> : null}
		</li>
	);
}

function HunkActions({ hunk, comment }: { hunk: ReviewHunk; comment: string }) {
	const { t } = useTranslation("sidebar");
	const pending = useStore(reviewStore, (state) => state.pendingTurn !== null);
	return (
		<div className="flex flex-col gap-1.5 px-3 pb-2">
			<div className="flex items-center gap-1">
				<Button
					type="button"
					variant={hunk.decision === "accepted" ? "default" : "outline"}
					size="sm"
					data-ui-action="writing.review.accept"
					aria-pressed={hunk.decision === "accepted"}
					disabled={pending}
					onClick={() =>
						void decideReviewHunk(
							hunk.id,
							hunk.decision === "accepted" ? "pending" : "accepted",
						)
					}
				>
					<Check aria-hidden />
					{t("writing.review.accept")}
				</Button>
				<Button
					type="button"
					variant={hunk.decision === "rejected" ? "default" : "outline"}
					size="sm"
					data-ui-action="writing.review.reject"
					aria-pressed={hunk.decision === "rejected"}
					disabled={pending}
					onClick={() =>
						void decideReviewHunk(
							hunk.id,
							hunk.decision === "rejected" ? "pending" : "rejected",
						)
					}
				>
					<X aria-hidden />
					{t("writing.review.reject")}
				</Button>
				<span className="min-w-0 flex-1" />
				<Button
					type="button"
					variant="ghost"
					size="icon-sm"
					aria-label={t("writing.review.locateBefore")}
					title={t("writing.review.locateBefore")}
					data-ui-action="writing.review.locateBefore"
					disabled={hunk.created}
					onClick={() => void locateReviewHunk(hunk, "base")}
				>
					<LocateFixed aria-hidden />
				</Button>
				<Button
					type="button"
					variant="ghost"
					size="icon-sm"
					aria-label={t("writing.review.locateAfter")}
					title={t("writing.review.locateAfter")}
					data-ui-action="writing.review.locateAfter"
					disabled={!hunk.after}
					onClick={() => void locateReviewHunk(hunk, "work")}
				>
					<LocateFixed className="text-emerald-600" aria-hidden />
				</Button>
			</div>
			<Textarea
				value={comment}
				rows={2}
				aria-label={t("writing.review.comment")}
				placeholder={t("writing.review.comment")}
				data-ui-action="writing.review.comment"
				className="min-h-0 resize-none text-xs"
				onChange={(event) => setReviewComment(hunk.id, event.target.value)}
			/>
		</div>
	);
}
