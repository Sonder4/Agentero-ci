import { describe, expect, it, vi } from "vitest";
import { createWritingSelectionGroup } from "@/components/writing/writing-selection-group";

describe("writing selection group", () => {
	it("notifies every pane and stops after unsubscribe", () => {
		const group = createWritingSelectionGroup(vi.fn());
		const first = vi.fn();
		const second = vi.fn();
		const offFirst = group.subscribe(first);
		const offSecond = group.subscribe(second);

		const start = { path: "thesis/body.tex", line: 3, column: 9 };
		group.announce("source", start);
		expect(first).toHaveBeenLastCalledWith("source", start);
		expect(second).toHaveBeenLastCalledWith("source", start);

		offFirst();
		group.announce("pdf");
		expect(first).toHaveBeenCalledTimes(1);
		expect(second).toHaveBeenLastCalledWith("pdf", undefined);

		offSecond();
		group.announce("source");
		expect(second).toHaveBeenCalledTimes(2);
	});
});
