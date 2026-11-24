import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// Path identity follows the desktop OS (Linux preserves case). Pin it per test
// instead of inheriting whatever platform the test runner happens to report.
const platform = vi.hoisted(() => ({ os: "windows" as "windows" | "linux" }));
vi.mock("@/lib/core/tauri", async (importOriginal) => ({
	...(await importOriginal<typeof import("@/lib/core/tauri")>()),
	getPlatformOS: () => platform.os,
}));

import { createPathRemapper } from "@/lib/core/path";
import { remapWritingPaths, writingStore } from "@/lib/writing/store";

afterEach(() => {
	platform.os = "windows";
});

describe("remapWritingPaths", () => {
	beforeEach(() => {
		writingStore.setState({
			vaultPath: null,
			activeRoot: "/vault/thesis/paper/main.tex",
			activeFile: "/vault/thesis/paper/sections/intro.tex",
			openFiles: [
				"/vault/thesis/paper/main.tex",
				"/vault/thesis/paper/sections/intro.tex",
				"/vault/thesis/paper/other.tex",
			],
			recents: ["/vault/thesis/paper/main.tex"],
		});
	});

	it("moves open files when their folder is moved", () => {
		remapWritingPaths([
			{
				from: "/vault/thesis/paper/sections",
				to: "/vault/thesis/paper/chapters",
			},
		]);
		const state = writingStore.getState();
		expect(state.activeFile).toBe("/vault/thesis/paper/chapters/intro.tex");
		expect(state.openFiles).toEqual([
			"/vault/thesis/paper/main.tex",
			"/vault/thesis/paper/chapters/intro.tex",
			"/vault/thesis/paper/other.tex",
		]);
	});

	it("follows a moved project root and keeps recents in sync", () => {
		remapWritingPaths([
			{
				from: "/vault/thesis/paper/main.tex",
				to: "/vault/thesis/renamed/main.tex",
			},
		]);
		const state = writingStore.getState();
		expect(state.activeRoot).toBe("/vault/thesis/renamed/main.tex");
		expect(state.recents).toEqual(["/vault/thesis/renamed/main.tex"]);
	});
});

describe("createPathRemapper", () => {
	it("normalizes Windows moves but preserves unmatched paths and directory boundaries", () => {
		const remap = createPathRemapper([
			{ from: "C:/Vault/Paper/", to: "D:/Work/New/" },
		]);
		expect(remap(String.raw`c:\vault\paper\Main.tex`)).toBe(
			"D:/Work/New/Main.tex",
		);
		expect(remap("c:/vault/paper")).toBe("D:/Work/New");
		const unmatched = String.raw`C:\Vault\Paperwork\Main.tex`;
		expect(remap(unmatched)).toBe(unmatched);
	});

	it("matches case-sensitively on Linux while still normalizing separators", () => {
		platform.os = "linux";
		const remap = createPathRemapper([
			{ from: "/Vault/Paper/", to: "/Work/New/" },
		]);
		expect(remap("/Vault/Paper/Main.tex")).toBe("/Work/New/Main.tex");
		expect(remap(String.raw`\Vault\Paper\Main.tex`)).toBe("/Work/New/Main.tex");
		expect(remap("/vault/paper/Main.tex")).toBe("/vault/paper/Main.tex");
	});

	it("uses the first matching move without chaining through later moves", () => {
		const remap = createPathRemapper([
			{ from: "/vault/old", to: "/vault/new" },
			{ from: "/vault/old/main.tex", to: "/vault/specific.tex" },
			{ from: "/vault/new", to: "/vault/final" },
		]);
		expect(remap("/vault/old/main.tex")).toBe("/vault/new/main.tex");
	});
});
