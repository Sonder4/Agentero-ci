// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";

import { controlSnapshot } from "@/lib/shell/commands/desktop-ui-actions";
import { judgeControls } from "@/lib/shell/commands/desktop-ui-target";

// #33: scripts read the effective theme from the read-only probe
// `shell.theme.current` (`state.value` is `dark` or `light`), so night-mode
// checks can use `ui assert` / `ui wait --state value=dark` instead of pixels.

function probe(value: string) {
	const el = document.createElement("span");
	el.dataset.uiAction = "shell.theme.current";
	el.dataset.uiValue = value;
	el.className = "sr-only";
	el.textContent = value;
	document.body.append(el);
	return el;
}

afterEach(() => {
	document.body.replaceChildren();
});

describe("theme state probe", () => {
	it("reports data-ui-value as the control's state value", () => {
		const el = probe("dark");
		const snap = controlSnapshot({
			id: "shell.theme.current",
			label: "Current theme",
			element: el,
		});
		expect(snap.id).toBe("shell.theme.current");
		expect(snap.state).toEqual({ value: "dark" });
		expect(snap.disabled).toBe(false);
	});

	it("follows the attribute when the theme changes", () => {
		const el = probe("dark");
		el.dataset.uiValue = "light";
		const snap = controlSnapshot({ label: "Current theme", element: el });
		expect(snap.state?.value).toBe("light");
	});

	it("satisfies a value predicate and rejects the other theme", () => {
		const el = probe("dark");
		const snaps = [
			controlSnapshot({
				id: "shell.theme.current",
				label: "Current theme",
				element: el,
			}),
		];
		const dark = judgeControls(snaps, { state: { value: "dark" } });
		const light = judgeControls(snaps, { state: { value: "light" } });
		expect(dark.pass).toBe(true);
		expect(dark.matched).toHaveLength(1);
		expect(light.pass).toBe(false);
		expect(light.matched).toHaveLength(0);
	});

	it("does not let data-ui-value override a real input's value", () => {
		const input = document.createElement("input");
		input.value = "typed";
		input.dataset.uiValue = "ignored";
		document.body.append(input);
		const snap = controlSnapshot({ label: "Field", element: input });
		expect(snap.state?.value).toBe("typed");
	});
});
