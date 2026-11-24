// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
	isNightModeTime,
	nextNightModeBoundary,
	nightModeActive,
	watchNightMode,
} from "@/lib/ui/night-mode";

/** Local wall-clock time on a fixed day, so results do not depend on TZ. */
function at(hours: number, minutes = 0, day = 10): Date {
	return new Date(2026, 5, day, hours, minutes, 0, 0);
}

describe("night mode schedule", () => {
	it("accepts only zero-padded 24-hour times", () => {
		expect(isNightModeTime("00:00")).toBe(true);
		expect(isNightModeTime("23:59")).toBe(true);
		expect(isNightModeTime("24:00")).toBe(false);
		expect(isNightModeTime("7:30")).toBe(false);
		expect(isNightModeTime(null)).toBe(false);
	});

	it("covers a same-day window including its start but not its end", () => {
		expect(nightModeActive(at(1), "01:00", "06:00")).toBe(true);
		expect(nightModeActive(at(5, 59), "01:00", "06:00")).toBe(true);
		expect(nightModeActive(at(6), "01:00", "06:00")).toBe(false);
		expect(nightModeActive(at(0, 59), "01:00", "06:00")).toBe(false);
	});

	it("wraps a window that crosses midnight", () => {
		expect(nightModeActive(at(22), "22:00", "06:00")).toBe(true);
		expect(nightModeActive(at(23, 59), "22:00", "06:00")).toBe(true);
		expect(nightModeActive(at(0), "22:00", "06:00")).toBe(true);
		expect(nightModeActive(at(5, 59), "22:00", "06:00")).toBe(true);
		expect(nightModeActive(at(6), "22:00", "06:00")).toBe(false);
		expect(nightModeActive(at(21, 59), "22:00", "06:00")).toBe(false);
	});

	it("treats an empty window as never active and without boundaries", () => {
		expect(nightModeActive(at(3), "03:00", "03:00")).toBe(false);
		expect(nextNightModeBoundary(at(3), "03:00", "03:00")).toBeNull();
	});

	it("finds the next boundary on the following minute, across midnight", () => {
		expect(nextNightModeBoundary(at(21, 30), "22:00", "06:00")).toBe(
			at(22).getTime(),
		);
		expect(nextNightModeBoundary(at(23), "22:00", "06:00")).toBe(
			at(6, 0, 11).getTime(),
		);
		// Mid-minute: the boundary lands on a whole minute, never in the past.
		const now = new Date(at(21, 59).getTime() + 30_000);
		expect(nextNightModeBoundary(now, "22:00", "06:00")).toBe(at(22).getTime());
	});
});

describe("watchNightMode", () => {
	const schedule = {
		nightModeEnabled: true,
		nightModeStart: "22:00",
		nightModeEnd: "06:00",
	};

	beforeEach(() => {
		vi.useFakeTimers({
			toFake: [
				"setTimeout",
				"clearTimeout",
				"setInterval",
				"clearInterval",
				"Date",
				"performance",
			],
		});
	});

	afterEach(() => {
		vi.useRealTimers();
		vi.restoreAllMocks();
	});

	it("reports inactive once and schedules nothing when disabled", () => {
		vi.setSystemTime(at(23));
		const apply = vi.fn();
		const stop = watchNightMode(
			{ ...schedule, nightModeEnabled: false },
			apply,
		);
		expect(apply.mock.calls).toEqual([[false]]);
		expect(vi.getTimerCount()).toBe(0);
		stop();
	});

	it("treats an identical start and end as disabled", () => {
		vi.setSystemTime(at(23));
		const apply = vi.fn();
		watchNightMode({ ...schedule, nightModeEnd: "22:00" }, apply)();
		expect(apply.mock.calls).toEqual([[false]]);
	});

	it("switches on and off at the boundaries of a window crossing midnight", () => {
		vi.setSystemTime(at(21, 59));
		const apply = vi.fn();
		const stop = watchNightMode(schedule, apply);
		expect(apply).toHaveBeenLastCalledWith(false);

		vi.advanceTimersByTime(60_000);
		expect(apply).toHaveBeenLastCalledWith(true);

		vi.advanceTimersByTime(8 * 60 * 60_000);
		expect(apply).toHaveBeenLastCalledWith(false);
		expect(new Date().getHours()).toBe(6);
		stop();
	});

	it("re-evaluates after the wall clock jumps without monotonic time (sleep)", () => {
		vi.setSystemTime(at(20));
		const apply = vi.fn();
		const stop = watchNightMode(schedule, apply);
		expect(apply).toHaveBeenLastCalledWith(false);

		// Sleep: Date jumps three hours while performance.now() does not move.
		vi.setSystemTime(at(23));
		vi.advanceTimersByTime(60_000);
		expect(apply).toHaveBeenLastCalledWith(true);
		stop();
	});

	it("re-evaluates when the window regains focus or becomes visible", () => {
		vi.setSystemTime(at(20));
		const apply = vi.fn();
		const stop = watchNightMode(schedule, apply);
		const calls = apply.mock.calls.length;

		window.dispatchEvent(new Event("focus"));
		document.dispatchEvent(new Event("visibilitychange"));
		expect(apply.mock.calls.length).toBe(calls + 2);
		stop();
	});

	it("re-evaluates when the time zone offset changes", () => {
		vi.setSystemTime(at(20));
		const apply = vi.fn();
		const stop = watchNightMode(schedule, apply);
		const calls = apply.mock.calls.length;

		const offset = new Date().getTimezoneOffset();
		vi.spyOn(Date.prototype, "getTimezoneOffset").mockReturnValue(offset + 60);
		vi.advanceTimersByTime(60_000);
		expect(apply.mock.calls.length).toBeGreaterThan(calls);
		stop();
	});

	it("stops every timer and listener on cleanup", () => {
		vi.setSystemTime(at(21, 59));
		const apply = vi.fn();
		const stop = watchNightMode(schedule, apply);
		stop();
		const calls = apply.mock.calls.length;

		expect(vi.getTimerCount()).toBe(0);
		vi.advanceTimersByTime(60 * 60_000);
		window.dispatchEvent(new Event("focus"));
		document.dispatchEvent(new Event("visibilitychange"));
		expect(apply.mock.calls.length).toBe(calls);
	});
});
