/**
 * The magic pen's wheel, after Papilot's stamp wheel (MIT, Copyright 2026 Cui
 * Chen): it opens on the selection, the pointer's direction lifts a segment
 * and a click takes it. Number keys pick a slot outright, arrow keys and
 * Enter work too, the center writes your own instruction instead, and
 * Escape or a click well outside closes it. Segments hold only icons; the
 * name of the lit one shows in the center and its instruction below.
 */

import {
	BookOpen,
	ChartColumn,
	CircleHelp,
	Code,
	Flag,
	FoldHorizontal,
	Globe,
	Lightbulb,
	Link2,
	ListChecks,
	type LucideIcon,
	MessageSquare,
	Pencil,
	PenLine,
	Pilcrow,
	SearchCheck,
	Sigma,
	Sparkles,
	SpellCheck,
	UnfoldHorizontal,
	WrapText,
	Wrench,
} from "lucide-react";
import {
	type CSSProperties,
	type ReactNode,
	useLayoutEffect,
	useMemo,
	useRef,
	useState,
} from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { cn } from "@/lib/core/utils";
import {
	closeMagicWheel,
	type MagicNote,
	type MagicNoteIcon,
	type MagicWheel,
	magicPenStore,
	magicSlotForKey,
	magicSlotKey,
	presetMagicNotes,
	resolveMagicNotes,
} from "@/lib/writing/magic-pen";
import { sendMagicNote, writeOwnMagicNote } from "@/lib/writing/magic-pen-send";

export const MAGIC_NOTE_ICON: Record<MagicNoteIcon, LucideIcon> = {
	sparkles: Sparkles,
	shorten: FoldHorizontal,
	runt: WrapText,
	link: Link2,
	verify: SearchCheck,
	pen: PenLine,
	spellcheck: SpellCheck,
	paragraph: Pilcrow,
	expand: UnfoldHorizontal,
	sigma: Sigma,
	book: BookOpen,
	lightbulb: Lightbulb,
	comments: MessageSquare,
	question: CircleHelp,
	flag: Flag,
	chart: ChartColumn,
	globe: Globe,
	code: Code,
	checklist: ListChecks,
	tool: Wrench,
};

/** The notes in the interface language, with the saved changes applied. */
export function useMagicNotes(): MagicNote[] {
	const { t } = useTranslation("sidebar");
	const saved = useStore(magicPenStore, (state) => state.saved);
	return useMemo(
		() =>
			resolveMagicNotes(
				saved,
				presetMagicNotes((key) => t(key as never)),
			),
		[saved, t],
	);
}

// The ring in CSS pixels: its edge, the hole that writes your own note, and
// where each slot's icon sits. Segments keep an even gap and round corners;
// the lit one lifts outward a little.
const OUTER = 96;
const INNER = 46;
const CONTENT = 71;
const GAP = 4;
const ROUND = 3;
const LIFT = 3;
const SIZE = OUTER * 2;
const rem = (px: number) => `${px / 16}rem`;

function at(radius: number, degrees: number): [number, number] {
	const radians = (degrees * Math.PI) / 180;
	return [Math.sin(radians) * radius, -Math.cos(radians) * radius];
}

/**
 * One segment around an angle measured clockwise from the top. The outline
 * is stroked in its own color with round joins, which rounds the corners, so
 * the path is inset by that stroke to keep the segment's size and gap.
 */
function segment(middle: number, step: number): string {
	const outer = OUTER - ROUND;
	const inner = INNER + ROUND;
	const pad = (radius: number) =>
		(Math.asin((GAP / 2 + ROUND) / radius) * 180) / Math.PI;
	const large = (radius: number) => (step - 2 * pad(radius) > 180 ? 1 : 0);
	const [ax, ay] = at(outer, middle - step / 2 + pad(outer));
	const [bx, by] = at(outer, middle + step / 2 - pad(outer));
	const [cx, cy] = at(inner, middle + step / 2 - pad(inner));
	const [dx, dy] = at(inner, middle - step / 2 + pad(inner));
	return `M${ax} ${ay}A${outer} ${outer} 0 ${large(outer)} 1 ${bx} ${by}L${cx} ${cy}A${inner} ${inner} 0 ${large(inner)} 0 ${dx} ${dy}Z`;
}

function lift(index: number, step: number): CSSProperties {
	const [x, y] = at(LIFT, index * step);
	return { "--lift-x": `${x}px`, "--lift-y": `${y}px` } as CSSProperties;
}

const SEGMENT = "fill-muted stroke-muted";
// Reduced motion keeps the color but not the movement.
const LIT_SEGMENT =
	"fill-accent stroke-accent motion-safe:[transform:translate(var(--lift-x),var(--lift-y))] motion-safe:transition-transform motion-safe:duration-150";

function Ring({
	notes,
	lit,
	children,
}: {
	notes: MagicNote[];
	lit: number | null;
	children: ReactNode;
}) {
	const step = 360 / Math.max(1, notes.length);
	return (
		<>
			<svg
				className="absolute inset-0 size-full overflow-visible"
				viewBox={`${-OUTER} ${-OUTER} ${SIZE} ${SIZE}`}
				aria-hidden="true"
			>
				<circle r={OUTER + 4} className="fill-popover" />
				{notes.map((note, index) =>
					index === lit ? null : (
						<path
							key={note.id}
							className={SEGMENT}
							strokeWidth={ROUND * 2}
							strokeLinejoin="round"
							d={segment(index * step, step)}
						/>
					),
				)}
				{lit !== null && notes[lit] ? (
					<path
						className={LIT_SEGMENT}
						style={lift(lit, step)}
						strokeWidth={ROUND * 2}
						strokeLinejoin="round"
						d={segment(lit * step, step)}
					/>
				) : null}
			</svg>
			{children}
		</>
	);
}

function slotStyle(index: number, count: number): CSSProperties {
	const [x, y] = at(CONTENT, (index * 360) / Math.max(1, count));
	return { left: `calc(50% + ${rem(x)})`, top: `calc(50% + ${rem(y)})` };
}

function CenterName({ note, index }: { note: MagicNote; index: number }) {
	return (
		<span className="flex max-w-[4.5rem] flex-col items-center gap-0.5 text-center font-medium text-xs leading-tight">
			<span className="line-clamp-2">{note.label}</span>
			<kbd className="rounded border border-border px-1 font-mono text-[0.625rem] text-muted-foreground">
				{magicSlotKey(index)}
			</kbd>
		</span>
	);
}

/** The open wheel, if any, over the whole window. */
export function MagicPenWheel() {
	const wheel = useStore(magicPenStore, (state) => state.wheel);
	return wheel ? <WheelOverlay wheel={wheel} /> : null;
}

function WheelOverlay({ wheel }: { wheel: MagicWheel }) {
	const { t } = useTranslation("sidebar");
	const notes = useMagicNotes();
	const overlay = useRef<HTMLDivElement>(null);
	const returnFocus = useRef<Element | null>(null);
	const [hover, setHover] = useState<number | null>(null);
	const cx = Math.max(
		OUTER + 16,
		Math.min(wheel.x, window.innerWidth - OUTER - 16),
	);
	const cy = Math.max(
		OUTER + 16,
		Math.min(wheel.y, window.innerHeight - OUTER - 64),
	);
	const step = 360 / Math.max(1, notes.length);
	useLayoutEffect(() => {
		returnFocus.current = document.activeElement;
		overlay.current?.focus({ preventScroll: true });
	}, []);

	const close = () => {
		closeMagicWheel();
		const previous = returnFocus.current;
		if (previous instanceof HTMLElement && previous.isConnected)
			previous.focus({ preventScroll: true });
	};
	const pick = (note: MagicNote) => {
		close();
		void sendMagicNote(note, wheel.target);
	};
	const free = () => {
		closeMagicWheel();
		void writeOwnMagicNote(wheel.target);
	};
	const slotAt = (px: number, py: number): number | "center" | null => {
		const dx = px - cx;
		const dy = py - cy;
		const distance = Math.hypot(dx, dy);
		if (distance < INNER) return "center";
		if (distance > OUTER + 64 || notes.length === 0) return null;
		const angle =
			((Math.atan2(dx, -dy) * 180) / Math.PI + 360 + step / 2) % 360;
		return Math.floor(angle / step) % notes.length;
	};
	const shown = hover === null ? undefined : notes[hover];

	return createPortal(
		<div
			ref={overlay}
			role="menu"
			tabIndex={-1}
			aria-label={t("writing.magic.title")}
			className="fixed inset-0 z-50 outline-none"
			onPointerDown={(event) => event.preventDefault()}
			onPointerMove={(event) => {
				const slot = slotAt(event.clientX, event.clientY);
				setHover(typeof slot === "number" ? slot : null);
			}}
			onClick={(event) => {
				if (event.target instanceof Element && event.target.closest("button"))
					return;
				const slot = slotAt(event.clientX, event.clientY);
				if (slot === "center") free();
				else if (slot === null) close();
				else if (notes[slot]) pick(notes[slot]);
			}}
			onKeyDown={(event) => {
				if (event.key === "Escape") {
					event.preventDefault();
					event.stopPropagation();
					close();
					return;
				}
				const keyed = magicSlotForKey(event.key, notes.length);
				if (keyed !== null && notes[keyed]) {
					event.preventDefault();
					pick(notes[keyed]);
					return;
				}
				if (event.key.startsWith("Arrow") && notes.length > 0) {
					event.preventDefault();
					// Focus follows, so Enter takes the lit slot.
					const forward =
						event.key === "ArrowRight" || event.key === "ArrowDown";
					const next =
						hover === null
							? forward
								? 0
								: notes.length - 1
							: (hover + (forward ? 1 : -1) + notes.length) % notes.length;
					overlay.current
						?.querySelectorAll<HTMLButtonElement>("[data-magic-slot]")
						[next]?.focus();
					setHover(next);
					return;
				}
				if (
					event.key === "Enter" &&
					!(event.target instanceof HTMLButtonElement)
				) {
					event.preventDefault();
					if (shown) pick(shown);
					else free();
				}
			}}
		>
			<div
				className="absolute -translate-x-1/2 -translate-y-1/2 rounded-full shadow-overlay"
				style={{ left: cx, top: cy, width: rem(SIZE), height: rem(SIZE) }}
			>
				<Ring notes={notes} lit={hover}>
					{notes.map((note, index) => {
						const Icon = MAGIC_NOTE_ICON[note.icon];
						return (
							<button
								key={note.id}
								type="button"
								role="menuitem"
								data-magic-slot=""
								data-ui-action={`writing.magic.slot.${note.id}`}
								aria-label={note.label}
								aria-keyshortcuts={magicSlotKey(index)}
								title={note.label}
								className={cn(
									"absolute flex size-9 -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full text-muted-foreground outline-none",
									hover === index && "text-accent-foreground",
								)}
								style={slotStyle(index, notes.length)}
								onFocus={() => setHover(index)}
								onPointerEnter={() => setHover(index)}
								onClick={() => pick(note)}
							>
								<Icon className="size-5" aria-hidden />
							</button>
						);
					})}
					<button
						type="button"
						role="menuitem"
						data-ui-action="writing.magic.free"
						aria-label={t("writing.magic.free")}
						title={t("writing.magic.free")}
						className="absolute top-1/2 left-1/2 flex size-[5.25rem] -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full text-brand outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring/50"
						onFocus={() => setHover(null)}
						onPointerEnter={() => setHover(null)}
						onClick={free}
					>
						{shown && hover !== null ? (
							<CenterName note={shown} index={hover} />
						) : (
							<Pencil className="size-5" aria-hidden />
						)}
					</button>
				</Ring>
			</div>
			{shown ? (
				<p
					aria-live="polite"
					className="absolute w-max max-w-[18rem] -translate-x-1/2 rounded-md bg-popover px-2.5 py-1.5 text-popover-foreground text-xs leading-relaxed shadow-overlay"
					style={{ left: cx, top: cy + OUTER + 12 }}
				>
					{shown.instruction}
				</p>
			) : null}
		</div>,
		document.body,
	);
}

/** The same ring, still, for settings: where each note sits and its key. */
export function MagicRingPreview({
	notes,
	highlight,
}: {
	notes: MagicNote[];
	highlight: number | null;
}) {
	const shown = highlight === null ? undefined : notes[highlight];
	return (
		<div
			className="relative shrink-0 rounded-full shadow-overlay"
			style={{ width: rem(SIZE), height: rem(SIZE) }}
			aria-hidden
		>
			<Ring notes={notes} lit={highlight}>
				{notes.map((note, index) => {
					const Icon = MAGIC_NOTE_ICON[note.icon];
					return (
						<span
							key={note.id}
							className={cn(
								"absolute flex size-9 -translate-x-1/2 -translate-y-1/2 items-center justify-center text-muted-foreground",
								highlight === index && "text-accent-foreground",
							)}
							style={slotStyle(index, notes.length)}
						>
							<Icon className="size-5" />
						</span>
					);
				})}
				<span className="absolute top-1/2 left-1/2 flex -translate-x-1/2 -translate-y-1/2 items-center justify-center text-brand">
					{shown && highlight !== null ? (
						<CenterName note={shown} index={highlight} />
					) : (
						<Pencil className="size-5" />
					)}
				</span>
			</Ring>
		</div>
	);
}
