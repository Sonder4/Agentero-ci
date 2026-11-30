import { type RefObject, useEffect, useRef } from "react";
import { shellFractionToUnrotatedPdf } from "@/lib/pdf/page-frame";
import {
	INK_COLOR,
	type InkEntry,
	type InkPoint,
	type InkStroke,
} from "@/lib/pdf/tablet-ink";

type Props = {
	shell: RefObject<HTMLDivElement | null>;
	page: number;
	rotation: number;
	width: number;
	height: number;
	eraser: boolean;
	entries: InkEntry[] | null;
	change: (stroke: InkStroke, erase?: InkEntry) => Promise<void>;
};

function lineWidth(point: InkPoint, width: number, height: number): number {
	return Math.min(width, height) * (0.0014 + point.pressure * 0.003);
}

function draw(
	context: CanvasRenderingContext2D,
	color: number,
	from: InkPoint,
	to: InkPoint,
) {
	const { width, height } = context.canvas;
	context.strokeStyle =
		context.fillStyle = `#${(color & 0xffffff).toString(16).padStart(6, "0")}`;
	context.globalAlpha = (color >>> 24) / 255;
	context.lineWidth = lineWidth(to, width, height);
	context.lineCap = "round";
	context.beginPath();
	if (from === to) {
		context.arc(
			to.x * width,
			to.y * height,
			context.lineWidth / 2,
			0,
			2 * Math.PI,
		);
		context.fill();
	} else {
		context.moveTo(from.x * width, from.y * height);
		context.lineTo(to.x * width, to.y * height);
		context.stroke();
	}
}

function paintStroke(context: CanvasRenderingContext2D, stroke: InkStroke) {
	for (let index = 0; index < stroke.points.length; index++) {
		const sample = stroke.points[index];
		draw(context, stroke.color, stroke.points[index - 1] ?? sample, sample);
	}
}

function nearestStroke(
	entries: InkEntry[],
	point: InkPoint,
	width: number,
	height: number,
) {
	return entries
		.slice()
		.reverse()
		.find(({ stroke }) =>
			stroke.points.some(
				(sample) =>
					Math.hypot(
						(sample.x - point.x) * width,
						(sample.y - point.y) * height,
					) <= 18,
			),
		);
}

function clamp(value: number): number {
	return Math.max(0, Math.min(1, value));
}

export function TabletInkLayer({
	shell,
	page,
	rotation,
	width,
	height,
	eraser,
	entries,
	change,
}: Props) {
	const persistent = useRef<HTMLCanvasElement>(null);
	const preview = useRef<HTMLCanvasElement>(null);
	const cursor = useRef<HTMLSpanElement>(null);
	const entriesRef = useRef(entries);
	entriesRef.current = entries;
	const eraserRef = useRef(eraser);
	eraserRef.current = eraser;
	const pending = useRef(new Map<string, InkStroke>());
	const dpr = Math.min(
		window.devicePixelRatio || 1,
		2,
		2048 / Math.max(width, height, 1),
	);
	const canvasWidth = Math.max(1, Math.ceil(width * dpr));
	const canvasHeight = Math.max(1, Math.ceil(height * dpr));

	useEffect(() => {
		const context = persistent.current?.getContext("2d");
		if (!context) return;
		context.clearRect(0, 0, canvasWidth, canvasHeight);
		for (const { stroke } of entries ?? []) {
			if (stroke.page !== page) continue;
			pending.current.delete(stroke.id);
			paintStroke(context, stroke);
		}
		for (const stroke of pending.current.values()) paintStroke(context, stroke);
	}, [entries, page, canvasWidth, canvasHeight]);

	useEffect(() => {
		const element = shell.current;
		const context = preview.current?.getContext("2d");
		if (!element || !context) return;
		let pointerId: number | null = null;
		let ink: InkStroke | null = null;
		let box: DOMRect | null = null;
		let penNearUntil = 0;
		let suppressClick = false;
		const clear = () => context.clearRect(0, 0, canvasWidth, canvasHeight);
		const sample = (event: PointerEvent, rect: DOMRect): InkPoint => {
			const position = shellFractionToUnrotatedPdf(
				{
					x: (event.clientX - rect.left) / rect.width,
					y: (event.clientY - rect.top) / rect.height,
				},
				rotation,
				rect.width,
				rect.height,
				1,
			);
			return {
				x: clamp(position.x),
				y: clamp(position.y),
				pressure: clamp(event.pressure || 0.5),
				tilt:
					(Math.min(90, Math.hypot(event.tiltX, event.tiltY)) * Math.PI) / 180,
			};
		};
		const stop = (event: Event) => {
			event.preventDefault();
			event.stopImmediatePropagation();
		};
		const fingerGuard = (event: TouchEvent) => {
			if (pointerId !== null || performance.now() < penNearUntil) stop(event);
		};
		const down = (event: PointerEvent) => {
			if (
				event.pointerType !== "pen" ||
				pointerId !== null ||
				!entriesRef.current
			)
				return;
			if (
				(event.target as HTMLElement).closest?.(
					"[data-pdf-chrome], button, input, textarea",
				)
			)
				return;
			box = element.getBoundingClientRect();
			if (!box.width || !box.height) return;
			stop(event);
			pointerId = event.pointerId;
			element.setPointerCapture(event.pointerId);
			suppressClick = true;
			const point = sample(event, box);
			if (
				eraserRef.current ||
				(event.buttons & (2 | 32)) !== 0 ||
				event.button === 5
			) {
				const hit = nearestStroke(
					entriesRef.current.filter(({ stroke }) => stroke.page === page),
					point,
					width,
					height,
				);
				if (hit) void change(hit.stroke, hit);
				return;
			}
			ink = {
				id: crypto.randomUUID(),
				page,
				color: INK_COLOR,
				points: [point],
			};
			draw(context, ink.color, point, point);
		};
		const move = (event: PointerEvent) => {
			if (event.pointerType !== "pen") return;
			penNearUntil = performance.now() + 120;
			if (cursor.current) {
				cursor.current.hidden = event.buttons !== 0;
				if (event.buttons === 0) {
					const point = sample(event, element.getBoundingClientRect());
					cursor.current.style.transform = `translate(${point.x * width}px,${point.y * height}px)`;
				}
			}
			if (event.pointerId !== pointerId || !box) return;
			stop(event);
			if (!ink) return;
			const coalesced = event.getCoalescedEvents?.();
			for (const update of coalesced?.length ? coalesced : [event]) {
				const length = ink.points.length;
				if (length >= 2400)
					ink.points = ink.points.filter(
						(_sample, index) => index % 2 === 0 || index === length - 1,
					);
				const point = sample(update, box);
				const previous = ink.points[ink.points.length - 1];
				if (
					Math.hypot(
						(point.x - previous.x) * width,
						(point.y - previous.y) * height,
					) < 0.5
				)
					continue;
				ink.points.push(point);
				draw(context, ink.color, previous, point);
			}
		};
		const finish = (event: PointerEvent) => {
			if (event.pointerId !== pointerId) return;
			stop(event);
			pointerId = null;
			const stroke = ink;
			ink = null;
			box = null;
			clear();
			if (!stroke || event.type !== "pointerup") return;
			pending.current.set(stroke.id, stroke);
			const surface = persistent.current?.getContext("2d");
			if (surface) paintStroke(surface, stroke);
			void change(stroke).finally(() => pending.current.delete(stroke.id));
		};
		const leave = () => {
			if (cursor.current) cursor.current.hidden = true;
		};
		const click = (event: MouseEvent) => {
			if (!suppressClick || (event as PointerEvent).pointerType !== "pen")
				return;
			suppressClick = false;
			stop(event);
		};
		const listeners = new AbortController();
		const capture = { capture: true, signal: listeners.signal };
		element.addEventListener("pointerdown", down, capture);
		element.addEventListener("pointermove", move, capture);
		element.addEventListener("pointerup", finish, capture);
		element.addEventListener("pointercancel", finish, capture);
		element.addEventListener("lostpointercapture", finish, capture);
		element.addEventListener("pointerleave", leave, capture);
		element.addEventListener("click", click, capture);
		document.addEventListener("touchstart", fingerGuard, {
			...capture,
			passive: false,
		});
		return () => {
			listeners.abort();
			clear();
		};
	}, [shell, page, rotation, width, height, canvasWidth, canvasHeight, change]);

	return (
		<div
			aria-hidden="true"
			className="pointer-events-none absolute inset-0 z-[6]"
		>
			<canvas
				ref={persistent}
				width={canvasWidth}
				height={canvasHeight}
				className="absolute inset-0 size-full"
			/>
			<canvas
				ref={preview}
				width={canvasWidth}
				height={canvasHeight}
				className="absolute inset-0 size-full"
			/>
			<span
				ref={cursor}
				hidden
				className="absolute -top-1 -left-1 size-2 rounded-full border border-yellow-300 bg-black/30"
			/>
		</div>
	);
}
