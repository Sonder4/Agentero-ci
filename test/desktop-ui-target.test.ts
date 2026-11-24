import { describe, expect, it } from "vitest";
import {
	type ControlSnapshot,
	countSatisfied,
	fail,
	hasPredicates,
	judgeControls,
	matchesState,
	stateText,
	UiActionError,
} from "@/lib/shell/commands/desktop-ui-target";

const token: ControlSnapshot = {
	id: "settings.github.token",
	label: "Token",
	role: "textbox",
	state: { value: "ghp_example" },
	visible: true,
};
const toggle: ControlSnapshot = {
	id: "settings.nightMode.toggle",
	label: "Night mode",
	role: "switch",
	state: { checked: true },
	visible: false,
};
const disabled: ControlSnapshot = {
	label: "Save",
	role: "button",
	disabled: true,
	visible: true,
};

describe("stateText", () => {
	it("reads unreported boolean keys as false and other keys as empty", () => {
		expect(stateText(token, "checked")).toBe("false");
		expect(stateText(token, "min")).toBe("");
		expect(stateText(toggle, "checked")).toBe("true");
		expect(stateText(disabled, "disabled")).toBe("true");
		expect(stateText(token, "disabled")).toBe("false");
	});
});

describe("matchesState", () => {
	it("requires every state pair", () => {
		expect(matchesState(toggle, { state: { checked: "true" } })).toBe(true);
		expect(
			matchesState(toggle, { state: { checked: "true", focused: "true" } }),
		).toBe(false);
		expect(matchesState(toggle, { state: { checked: "false" } })).toBe(false);
	});

	it("matches text against the name or the value", () => {
		expect(matchesState(token, { text: "Tok" })).toBe(true);
		expect(matchesState(token, { text: "ghp_" })).toBe(true);
		expect(matchesState(token, { text: "missing" })).toBe(false);
	});

	it("honours the viewport predicate", () => {
		expect(matchesState(toggle, { visible: true })).toBe(false);
		expect(matchesState(token, { visible: true })).toBe(true);
		expect(matchesState(toggle, {})).toBe(true);
	});
});

describe("countSatisfied", () => {
	it("treats gone, count and presence distinctly", () => {
		expect(countSatisfied(0, { gone: true })).toBe(true);
		expect(countSatisfied(1, { gone: true })).toBe(false);
		expect(countSatisfied(2, { count: 2 })).toBe(true);
		expect(countSatisfied(3, { count: 2 })).toBe(false);
		expect(countSatisfied(0, { count: 0 })).toBe(true);
		expect(countSatisfied(1, {})).toBe(true);
		expect(countSatisfied(0, {})).toBe(false);
	});
});

describe("hasPredicates", () => {
	it("leaves a plain presence or gone wait on the old path", () => {
		expect(hasPredicates({})).toBe(false);
		expect(hasPredicates({ gone: true })).toBe(false);
		expect(hasPredicates({ state: {} })).toBe(false);
		expect(hasPredicates({ state: { checked: "true" } })).toBe(true);
		expect(hasPredicates({ text: "x" })).toBe(true);
		expect(hasPredicates({ count: 0 })).toBe(true);
		expect(hasPredicates({ occurrence: 1 })).toBe(true);
		expect(hasPredicates({ visible: true })).toBe(true);
	});
});

describe("judgeControls", () => {
	const twins: ControlSnapshot[] = [
		{ label: "Close", role: "button", state: { pressed: false } },
		{ label: "Close", role: "button", state: { pressed: true } },
	];

	it("passes when at least one candidate matches", () => {
		const verdict = judgeControls(twins, { state: { pressed: "true" } });
		expect(verdict.pass).toBe(true);
		expect(verdict.matched).toEqual([twins[1]]);
		expect(verdict.candidates).toHaveLength(2);
	});

	it("judges only the requested occurrence", () => {
		expect(
			judgeControls(twins, { occurrence: 1, state: { pressed: "true" } }).pass,
		).toBe(false);
		expect(
			judgeControls(twins, { occurrence: 2, state: { pressed: "true" } }).pass,
		).toBe(true);
		const outOfRange = judgeControls(twins, { occurrence: 3 });
		expect(outOfRange.pass).toBe(false);
		expect(outOfRange.candidates).toEqual([]);
	});

	it("counts satisfying controls, and gone means none satisfy", () => {
		expect(judgeControls(twins, { count: 2 }).pass).toBe(true);
		expect(judgeControls(twins, { count: 1 }).pass).toBe(false);
		expect(
			judgeControls(twins, { gone: true, state: { pressed: "true" } }).pass,
		).toBe(false);
		expect(judgeControls([], { gone: true }).pass).toBe(true);
		expect(judgeControls([], {}).pass).toBe(false);
	});
});

describe("fail", () => {
	it("carries the code and optional details", () => {
		try {
			fail("assert_failed", "no", { matched: 0 });
		} catch (error) {
			expect(error).toBeInstanceOf(UiActionError);
			expect((error as UiActionError).code).toBe("assert_failed");
			expect((error as UiActionError).details).toEqual({ matched: 0 });
			return;
		}
		throw new Error("fail did not throw");
	});
});
