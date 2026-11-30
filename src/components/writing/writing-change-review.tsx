/**
 * The review's Changes view, laid out like a code diff on the typeset paper
 * (after Papilot): unchanged context from the edited copy's PDF, and at each
 * change a slim header, the before band tinted red and the after band tinted
 * green with the changed words marked on the page. Long unchanged stretches
 * fold into a gap. A change's actions show on hover or focus so reading
 * stays clean. Notes go to the Agent with the next message.
 */

import { diffWordsWithSpace } from "diff";
import {
	Check,
	ChevronLeft,
	ChevronRight,
	Code2,
	Hammer,
	Loader2,
	MessageSquare,
	X,
} from "lucide-react";
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { Textarea } from "@/components/ui/textarea";
import type { ReviewHunk, ReviewSnapshot } from "@/lib/core/bindings";
import { cn } from "@/lib/core/utils";
import {
	decideReviewHunk,
	draftReviewFix,
	reviewCopyDir,
	reviewPdfPath,
	reviewStore,
	selectReviewHunk,
	setReviewComment,
} from "@/lib/writing/review";
import {
	buildReviewLayout,
	type PdfRef,
	type ReviewChange,
	type ReviewSegment,
} from "@/lib/writing/review-layout";
import {
	type Band,
	type Mark,
	type RenderedBand,
	renderBand,
	wordMarks,
} from "@/lib/writing/review-pdf";

type Tone = "plain" | "before" | "after";

/** Main area of the Changes view. */
export function WritingReviewChanges() {
	const { t } = useTranslation("sidebar");
	const task = useStore(reviewStore, (state) => state.task);
	const pending = useStore(reviewStore, (state) => state.pendingTurn !== null);
	const builds = useStore(reviewStore, (state) => state.builds);
	const revisions = useStore(reviewStore, (state) => state.revisions);
	const [segments, setSegments] = useState<ReviewSegment[] | null>(null);
	const basePath =
		task && revisions.base > 0 ? reviewPdfPath(task, "base") : null;
	const workPath =
		task && revisions.work > 0 ? reviewPdfPath(task, "work") : null;
	const base = useMemo(
		() => pdfRef(basePath, revisions.base),
		[basePath, revisions.base],
	);
	const work = useMemo(
		() => pdfRef(workPath, revisions.work),
		[workPath, revisions.work],
	);

	useEffect(() => {
		if (!task || !base || !work) {
			setSegments(null);
			return;
		}
		let cancelled = false;
		setSegments(null);
		void buildReviewLayout({
			task,
			base,
			work,
			baseDir: reviewCopyDir(task, "base"),
			workDir: reviewCopyDir(task, "work"),
		})
			.then((next) => {
				if (!cancelled) setSegments(next);
			})
			.catch(() => {
				if (!cancelled) setSegments([]);
			});
		return () => {
			cancelled = true;
		};
	}, [task, base, work]);

	if (!task) return null;
	const building = builds.base === "running" || builds.work === "running";
	return (
		<div className="h-full min-h-0 overflow-y-auto bg-muted/40">
			<div className="mx-auto max-w-[56rem] bg-white py-3 text-neutral-900 shadow-xs">
				{builds.work === "failed" ? (
					<div
						role="alert"
						className="mx-3 mb-2 flex items-center gap-2 rounded-md border border-red-200 bg-red-50 px-3 py-1.5 text-sm"
					>
						<span className="min-w-0 flex-1 text-red-700">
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
					<Status
						busy={pending}
						text={
							pending ? t("writing.review.waiting") : t("writing.review.empty")
						}
					/>
				) : !segments || !base || !work ? (
					building || !segments ? (
						<Status busy text={t("writing.compiling")} />
					) : null
				) : (
					segments.map((segment) => (
						<SegmentView
							key={segment.key}
							segment={segment}
							task={task}
							base={base}
							work={work}
						/>
					))
				)}
			</div>
		</div>
	);
}

function pdfRef(path: string | null, revision: number): PdfRef | null {
	return path ? { pdfPath: path, revision: String(revision) } : null;
}

function Status({ busy, text }: { busy: boolean; text: string }) {
	return (
		<div className="flex flex-col items-center gap-2 py-16 text-center text-neutral-500 text-sm">
			{busy ? (
				<Loader2
					className="size-5 animate-spin motion-reduce:animate-none"
					aria-hidden
				/>
			) : null}
			<p>{text}</p>
		</div>
	);
}

function SegmentView({
	segment,
	task,
	base,
	work,
}: {
	segment: ReviewSegment;
	task: ReviewSnapshot;
	base: PdfRef;
	work: PdfRef;
}) {
	const { t } = useTranslation("sidebar");
	const [open, setOpen] = useState(false);
	switch (segment.kind) {
		case "context":
			return <BandImage pdf={work} band={segment.band} tone="plain" />;
		case "gap":
			if (open && segment.band)
				return <BandImage pdf={work} band={segment.band} tone="plain" />;
			return (
				<div className="my-1 flex items-center gap-2 px-4 text-caption text-neutral-400">
					<span className="h-px flex-1 bg-neutral-200" />
					{segment.band ? (
						<button
							type="button"
							data-ui-action={`writing.review.expand.${segment.key}`}
							onClick={() => setOpen(true)}
							className="rounded px-1.5 hover:bg-neutral-100 hover:text-neutral-700"
						>
							{t("writing.review.hiddenLines", { count: segment.lines })}
						</button>
					) : (
						<span>{t("writing.review.page", { page: segment.page })}</span>
					)}
					<span className="h-px flex-1 bg-neutral-200" />
				</div>
			);
		case "change":
			return (
				<ChangeView
					change={segment.change}
					task={task}
					base={base}
					work={work}
				/>
			);
		case "source":
			return (
				<ChangeView
					change={segment.change}
					task={task}
					base={base}
					work={work}
					sourceOnly
				/>
			);
	}
}

function ChangeView({
	change,
	task,
	base,
	work,
	sourceOnly = false,
}: {
	change: ReviewChange;
	task: ReviewSnapshot;
	base: PdfRef;
	work: PdfRef;
	sourceOnly?: boolean;
}) {
	const { t } = useTranslation("sidebar");
	const { hunk, number } = change;
	const selected = useStore(
		reviewStore,
		(state) => state.selectedHunkId === hunk.id,
	);
	const pending = useStore(reviewStore, (state) => state.pendingTurn !== null);
	const comment = useStore(
		reviewStore,
		(state) => state.comments[hunk.id] ?? "",
	);
	const [source, setSource] = useState(sourceOnly);
	const [noting, setNoting] = useState(false);
	const [compare, setCompare] = useState(false);
	const [marks, setMarks] = useState<{ before: Mark[]; after: Mark[] }>({
		before: [],
		after: [],
	});
	const root = useRef<HTMLElement>(null);

	useEffect(() => {
		if (selected)
			root.current?.scrollIntoView({ block: "nearest", behavior: "smooth" });
	}, [selected]);

	useEffect(() => {
		let cancelled = false;
		void wordMarks({
			before: change.before ? { ...base, band: change.before } : null,
			after: change.after ? { ...work, band: change.after } : null,
		})
			.then((next) => {
				if (!cancelled) setMarks(next);
			})
			.catch(() => undefined);
		return () => {
			cancelled = true;
		};
	}, [change, base, work]);

	const index = task.hunks.findIndex((item) => item.id === hunk.id);
	const step = (delta: number) => {
		const next = task.hunks[index + delta];
		if (next) selectReviewHunk(next.id);
	};
	const decide = (decision: "accepted" | "rejected") =>
		void decideReviewHunk(
			hunk.id,
			hunk.decision === decision ? "pending" : decision,
		);
	// A decided change shows the side it keeps; the header brings both back.
	const showBefore =
		Boolean(change.before) &&
		(compare || hunk.decision !== "accepted" || !change.after);
	const showAfter =
		Boolean(change.after) &&
		(compare || hunk.decision !== "rejected" || !change.before);
	const lines =
		hunk.after && hunk.afterStart
			? `${hunk.afterStart}-${hunk.afterStart + Math.max(0, hunk.after.replace(/\n$/, "").split("\n").length - 1)}`
			: String(Math.max(1, hunk.afterStart));

	return (
		<section
			ref={root}
			aria-label={t("writing.review.change", { n: number })}
			className={cn(
				"group/change my-1 border-y",
				selected ? "border-sky-300" : "border-transparent",
			)}
		>
			<header className="flex h-7 items-center gap-1 bg-sky-50 px-2 text-xs">
				<IconButton
					label={t("writing.review.previousHunk")}
					action={`writing.review.previous.${hunk.id}`}
					disabled={index <= 0}
					onClick={() => step(-1)}
					quiet
				>
					<ChevronLeft aria-hidden />
				</IconButton>
				<button
					type="button"
					data-ui-action={`writing.review.select.${hunk.id}`}
					aria-pressed={selected}
					aria-expanded={compare}
					onClick={() => {
						selectReviewHunk(hunk.id);
						setCompare((value) => !value);
					}}
					className="shrink-0 rounded px-1 font-medium text-neutral-800 outline-none focus-visible:ring-2 focus-visible:ring-sky-400"
				>
					{t("writing.review.change", { n: number })}
				</button>
				<IconButton
					label={t("writing.review.nextHunk")}
					action={`writing.review.next.${hunk.id}`}
					disabled={index >= task.hunks.length - 1}
					onClick={() => step(1)}
					quiet
				>
					<ChevronRight aria-hidden />
				</IconButton>
				<span className="ml-1 min-w-0 flex-1 truncate font-mono text-caption text-neutral-500">
					{hunk.section ? `§ ${hunk.section} · ` : ""}
					{hunk.path}:{lines}
					{hunk.created ? ` · ${t("writing.review.created")}` : ""}
				</span>
				{hunk.decision !== "pending" ? (
					<span
						className={cn(
							"shrink-0 text-caption",
							hunk.decision === "accepted"
								? "text-emerald-700"
								: "text-red-600",
						)}
					>
						{t(
							hunk.decision === "accepted"
								? "writing.review.accepted"
								: "writing.review.rejected",
						)}
					</span>
				) : null}
				<div
					className={cn(
						"flex shrink-0 items-center transition-opacity",
						selected
							? "opacity-100"
							: "opacity-0 group-focus-within/change:opacity-100 group-hover/change:opacity-100",
					)}
				>
					<IconButton
						label={t("writing.review.accept")}
						action={`writing.review.accept.${hunk.id}`}
						pressed={hunk.decision === "accepted"}
						disabled={pending}
						onClick={() => decide("accepted")}
						className="text-emerald-600 hover:bg-emerald-100 aria-pressed:bg-emerald-100"
					>
						<Check aria-hidden />
					</IconButton>
					<IconButton
						label={t("writing.review.reject")}
						action={`writing.review.reject.${hunk.id}`}
						pressed={hunk.decision === "rejected"}
						disabled={pending}
						onClick={() => decide("rejected")}
						className="text-red-600 hover:bg-red-100 aria-pressed:bg-red-100"
					>
						<X aria-hidden />
					</IconButton>
					<IconButton
						label={t("writing.review.comment")}
						action={`writing.review.comment.${hunk.id}`}
						pressed={noting || Boolean(comment)}
						onClick={() => setNoting((value) => !value)}
						className="text-sky-600 hover:bg-sky-100 aria-pressed:bg-sky-100"
					>
						<MessageSquare aria-hidden />
					</IconButton>
					<IconButton
						label={t("writing.review.source")}
						action={`writing.review.source.${hunk.id}`}
						pressed={source}
						onClick={() => setSource((value) => !value)}
						className="text-neutral-600 hover:bg-neutral-200 aria-pressed:bg-neutral-200"
					>
						<Code2 aria-hidden />
					</IconButton>
				</div>
			</header>
			{!sourceOnly && showBefore && change.before ? (
				<BandImage
					pdf={base}
					band={change.before}
					tone="before"
					marks={marks.before}
					label={t("writing.review.before")}
				/>
			) : null}
			{!sourceOnly && showAfter && change.after ? (
				<BandImage
					pdf={work}
					band={change.after}
					tone="after"
					marks={marks.after}
					label={t("writing.review.after")}
				/>
			) : null}
			{source ? <SourceDiff hunk={hunk} /> : null}
			{noting || comment ? (
				<div className="flex items-start gap-2 border-t border-sky-100 bg-sky-50/50 px-3 py-1.5">
					<MessageSquare
						className="mt-1.5 size-3.5 shrink-0 text-sky-600"
						aria-hidden
					/>
					<Textarea
						value={comment}
						rows={1}
						autoFocus={noting && !comment}
						aria-label={t("writing.review.comment")}
						placeholder={t("writing.review.commentHint")}
						data-ui-action={`writing.review.note.${hunk.id}`}
						className="min-h-0 resize-none border-0 bg-transparent px-0 py-1 text-sm text-neutral-900 shadow-none focus-visible:ring-0"
						onChange={(event) => setReviewComment(hunk.id, event.target.value)}
					/>
				</div>
			) : null}
		</section>
	);
}

function IconButton({
	label,
	action,
	pressed,
	disabled,
	onClick,
	quiet,
	className,
	children,
}: {
	label: string;
	action: string;
	pressed?: boolean;
	disabled?: boolean;
	onClick: () => void;
	quiet?: boolean;
	className?: string;
	children: ReactNode;
}) {
	return (
		<Button
			type="button"
			variant="ghost"
			aria-label={label}
			title={label}
			aria-pressed={pressed}
			data-ui-action={action}
			disabled={disabled}
			onClick={onClick}
			className={cn(
				"size-6 shrink-0 rounded p-0 [&_svg]:size-3.5",
				quiet && "text-neutral-500 hover:bg-sky-100",
				className,
			)}
		>
			{children}
		</Button>
	);
}

const TONES: Record<Tone, string> = {
	plain: "",
	before: "border-l-[3px] border-red-500 bg-red-50",
	after: "border-l-[3px] border-emerald-500 bg-emerald-50",
};

/** One band of a copy's page; marks are changed words on it. */
function BandImage({
	pdf,
	band,
	tone,
	marks,
	label,
}: {
	pdf: PdfRef;
	band: Band;
	tone: Tone;
	marks?: Mark[];
	label?: string;
}) {
	const [image, setImage] = useState<RenderedBand | null | "loading">(
		"loading",
	);
	useEffect(() => {
		let cancelled = false;
		setImage("loading");
		void renderBand(pdf.pdfPath, pdf.revision, band).then((next) => {
			if (!cancelled) setImage(next);
		});
		return () => {
			cancelled = true;
		};
	}, [pdf, band]);
	if (image === "loading")
		return <Skeleton className="mx-4 my-1 h-6 bg-neutral-100" />;
	if (!image) return null;
	return (
		<div className={cn("relative px-4", TONES[tone])}>
			<div className="relative" style={{ aspectRatio: image.aspect }}>
				<img
					src={image.url}
					alt={label ?? ""}
					aria-hidden={label ? undefined : true}
					draggable={false}
					className={cn(
						"absolute inset-0 size-full select-none",
						tone !== "plain" && "mix-blend-multiply",
					)}
				/>
				{marks?.map((mark) => (
					<span
						key={`${mark.left}:${mark.top}`}
						aria-hidden
						className={cn(
							"pointer-events-none absolute rounded-[2px] mix-blend-multiply",
							tone === "before"
								? "bg-red-300/60 bg-[linear-gradient(transparent_46%,rgb(220_38_38/0.75)_46%,rgb(220_38_38/0.75)_56%,transparent_56%)]"
								: "bg-emerald-300/60",
						)}
						style={{
							left: `${mark.left * 100}%`,
							top: `${mark.top * 100}%`,
							width: `${mark.width * 100}%`,
							height: `${mark.height * 100}%`,
						}}
					/>
				))}
			</div>
			{label ? (
				<span
					className={cn(
						"absolute top-0.5 right-1.5 text-[10px]",
						tone === "before" ? "text-red-600" : "text-emerald-700",
					)}
				>
					{label}
				</span>
			) : null}
		</div>
	);
}

/** The hunk's LaTeX as a code diff: removed and added lines, changed words marked. */
function SourceDiff({ hunk }: { hunk: ReviewHunk }) {
	const parts = diffWordsWithSpace(hunk.before, hunk.after);
	const side = (keep: "removed" | "added") =>
		parts
			.filter((part) => (keep === "removed" ? !part.added : !part.removed))
			.map((part) => ({
				value: part.value,
				changed:
					keep === "removed" ? Boolean(part.removed) : Boolean(part.added),
			}));
	return (
		<div className="border-t border-neutral-200 font-mono text-xs leading-5">
			{hunk.before ? (
				<CodeSide
					tone="before"
					start={hunk.beforeStart}
					parts={side("removed")}
				/>
			) : null}
			{hunk.after ? (
				<CodeSide tone="after" start={hunk.afterStart} parts={side("added")} />
			) : null}
		</div>
	);
}

function CodeSide({
	tone,
	start,
	parts,
}: {
	tone: "before" | "after";
	start: number;
	parts: { value: string; changed: boolean }[];
}) {
	// Split the parts into source lines, keeping word marks inside each line.
	const lines: { value: string; changed: boolean }[][] = [[]];
	for (const part of parts) {
		const pieces = part.value.split("\n");
		pieces.forEach((piece, index) => {
			if (index > 0) lines.push([]);
			if (piece) lines.at(-1)?.push({ value: piece, changed: part.changed });
		});
	}
	if (lines.length > 1 && lines.at(-1)?.length === 0) lines.pop();
	const sign = tone === "before" ? "-" : "+";
	let offset = 0;
	return (
		<div className={tone === "before" ? "bg-red-50" : "bg-emerald-50"}>
			{lines.map((line, row) => {
				offset += 1;
				return (
					<div key={`${tone}:${offset}`} className="flex">
						<span className="w-10 shrink-0 select-none pr-2 text-right text-neutral-400">
							{Math.max(1, start) + row}
						</span>
						<span
							className={cn(
								"w-4 shrink-0 select-none",
								tone === "before" ? "text-red-600" : "text-emerald-700",
							)}
						>
							{sign}
						</span>
						<span className="min-w-0 flex-1 whitespace-pre-wrap break-words pr-3">
							{line.map((piece, index) => (
								<span
									// Pieces of one line have no identity beyond their order.
									// biome-ignore lint/suspicious/noArrayIndexKey: stable within one render
									key={index}
									className={cn(
										piece.changed &&
											(tone === "before"
												? "bg-red-200 line-through decoration-red-500/60"
												: "bg-emerald-200"),
									)}
								>
									{piece.value}
								</span>
							))}
						</span>
					</div>
				);
			})}
		</div>
	);
}
