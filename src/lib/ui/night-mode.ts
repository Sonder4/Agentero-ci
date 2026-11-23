export const DEFAULT_NIGHT_MODE_START = "00:00";
export const DEFAULT_NIGHT_MODE_END = "06:00";

export function isNightModeTime(value: unknown): value is string {
	return typeof value === "string" && /^(?:[01]\d|2[0-3]):[0-5]\d$/.test(value);
}

const MINUTE_MS = 60_000;
const CLOCK_CHECK_MS = 60_000;

function localMinute(time: Date): number {
	return time.getHours() * 60 + time.getMinutes();
}

function parseMinute(time: string): number {
	return Number(time.slice(0, 2)) * 60 + Number(time.slice(3));
}

function containsMinute(minute: number, start: number, end: number): boolean {
	return start <= end
		? minute >= start && minute < end
		: minute >= start || minute < end;
}

export function nightModeActive(
	now: Date,
	start: string,
	end: string,
): boolean {
	return containsMinute(localMinute(now), parseMinute(start), parseMinute(end));
}

export function nextNightModeBoundary(
	now: Date,
	start: string,
	end: string,
): number | null {
	if (start === end) return null;
	const startMinute = parseMinute(start);
	const endMinute = parseMinute(end);
	const active = containsMinute(localMinute(now), startMinute, endMinute);
	const timestamp = now.getTime();
	const nextMinute = timestamp + MINUTE_MS - (timestamp % MINUTE_MS);
	// Step through real minutes so skipped and repeated local times on DST days
	// can change the theme at the transition itself (or twice on a fallback).
	for (
		let at = nextMinute;
		at <= timestamp + 48 * 60 * MINUTE_MS;
		at += MINUTE_MS
	) {
		if (
			containsMinute(localMinute(new Date(at)), startMinute, endMinute) !==
			active
		) {
			return at;
		}
	}
	return null;
}

export type NightModeSchedule = {
	nightModeEnabled: boolean;
	nightModeStart: string;
	nightModeEnd: string;
};

export function watchNightMode(
	{ nightModeEnabled, nightModeStart, nightModeEnd }: NightModeSchedule,
	apply: (active: boolean) => void,
): () => void {
	if (!nightModeEnabled || nightModeStart === nightModeEnd) {
		apply(false);
		return () => {};
	}
	let boundaryTimer: ReturnType<typeof setTimeout> | undefined;
	let wallTime: number;
	let monotonicTime: number;
	let offset: number;
	let zone: string;
	const timeZone = () => Intl.DateTimeFormat().resolvedOptions().timeZone;
	const update = () => {
		clearTimeout(boundaryTimer);
		const now = new Date();
		wallTime = now.getTime();
		monotonicTime = performance.now();
		offset = now.getTimezoneOffset();
		zone = timeZone();
		apply(nightModeActive(now, nightModeStart, nightModeEnd));
		const boundary = nextNightModeBoundary(now, nightModeStart, nightModeEnd);
		if (boundary !== null)
			boundaryTimer = setTimeout(update, Math.max(0, boundary - Date.now()));
	};
	const checkClock = () => {
		const now = new Date();
		const monotonic = performance.now();
		// WebViews do not offer a portable event for sleep, clock or zone changes.
		// The boundary has its own timer. This low-frequency check only notices drift.
		if (
			Math.abs(now.getTime() - wallTime - (monotonic - monotonicTime)) >=
				1_000 ||
			now.getTimezoneOffset() !== offset ||
			timeZone() !== zone
		)
			update();
	};
	const onVisible = () => {
		if (!document.hidden) update();
	};
	update();
	const clockTimer = setInterval(checkClock, CLOCK_CHECK_MS);
	document.addEventListener("visibilitychange", onVisible);
	document.addEventListener("resume", update);
	window.addEventListener("focus", update);
	window.addEventListener("pageshow", update);
	return () => {
		clearTimeout(boundaryTimer);
		clearInterval(clockTimer);
		document.removeEventListener("visibilitychange", onVisible);
		document.removeEventListener("resume", update);
		window.removeEventListener("focus", update);
		window.removeEventListener("pageshow", update);
	};
}
