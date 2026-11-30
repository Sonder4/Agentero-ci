// Error text shown to the user drops Unicode format characters (category Cf):
// bidi overrides / isolates could make a message read backwards or disguise a
// file name, and zero-width characters hide inside words. Ordinary CJK text,
// emoji (including ZWJ sequences) and line breaks are left as they are.
import { describe, expect, it, vi } from "vitest";

const h = vi.hoisted(() => ({
	error: vi.fn(),
	warning: vi.fn(),
	info: vi.fn(),
	success: vi.fn(),
	plain: vi.fn(),
}));

vi.mock("sonner", () => ({
	toast: Object.assign(h.plain, {
		error: h.error,
		warning: h.warning,
		info: h.info,
		success: h.success,
		dismiss: vi.fn(),
	}),
}));
vi.mock("@/lib/core/logger", async (importOriginal) => ({
	...(await importOriginal<typeof import("@/lib/core/logger")>()),
	reportNotificationError: vi.fn(),
}));

import { errorText, stripFormatChars } from "@/lib/core/error";
import {
	errorMessage,
	notifyAction,
	notifyError,
	notifyInfo,
	notifySuccess,
	notifyWarning,
	TOAST_TEXT_MAX,
	toastText,
} from "@/lib/core/notify";

const BIDI = [
	"\u202A",
	"\u202B",
	"\u202C",
	"\u202D",
	"\u202E",
	"\u2066",
	"\u2067",
	"\u2068",
	"\u2069",
];
const ZERO_WIDTH = ["\u200B", "\u200C", "\u200D", "\u2060", "\uFEFF", "\u00AD"];
const HAS_FORMAT = /\p{Cf}/u;

// "invoice\u202Efdp.exe" displays as "invoiceexe.pdf".
const DISGUISED = "failed to open invoice\u202Efdp.exe";
const HIDDEN = "pass\u200Bword\u200D expired\uFEFF";

describe("stripFormatChars", () => {
	it("drops bidi controls and zero-width characters", () => {
		for (const ch of [...BIDI, ...ZERO_WIDTH]) {
			expect(stripFormatChars(`a${ch}b`)).toBe("ab");
		}
		expect(stripFormatChars(DISGUISED)).toBe("failed to open invoicefdp.exe");
		expect(stripFormatChars(HIDDEN)).toBe("password expired");
	});

	it("keeps CJK text, emoji and line breaks", () => {
		const text =
			"无法导入「论文.pdf」：網路錯誤 ネットワーク 🙂👍🏽\n第二行\t完";
		expect(stripFormatChars(text)).toBe(text);
		// ZWJ sequences and a subdivision flag stay whole.
		for (const emoji of [
			"\u{1F469}\u200D\u{1F4BB}",
			"\u{1F468}\u200D\u{1F469}\u200D\u{1F467}",
			"\u{1F3F3}\uFE0F\u200D\u{1F308}",
			"\u{1F44D}\u{1F3FD}\u200D\u{1F525}",
			"\u{1F3F4}\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}\u{E007F}",
		]) {
			expect(stripFormatChars(`同步失败 ${emoji}`)).toBe(`同步失败 ${emoji}`);
		}
		// A joiner that does not sit between two emoji is still dropped.
		expect(stripFormatChars("🙂\u200Dabc")).toBe("🙂abc");
	});
});

describe("errorText", () => {
	it("strips format characters from every kind of thrown value", () => {
		for (const value of [
			new Error(DISGUISED),
			DISGUISED,
			{ message: DISGUISED },
			{ code: "x", detail: DISGUISED },
		]) {
			const text = errorText(value);
			expect(HAS_FORMAT.test(text)).toBe(false);
			expect(text).toContain("invoicefdp.exe");
		}
		expect(errorText(new Error(HIDDEN))).toBe("password expired");
	});

	it("leaves ordinary messages alone", () => {
		expect(errorText(new Error("网络连接失败 🙂"))).toBe("网络连接失败 🙂");
		expect(errorText("第一行\n第二行")).toBe("第一行\n第二行");
	});

	it("errorMessage strips them too", () => {
		expect(errorMessage(new Error(HIDDEN))).toBe("password expired");
		expect(errorMessage("论文 👍")).toBe("论文 👍");
	});
});

describe("toast text", () => {
	it("drops format characters before cutting to the limit", () => {
		// Exactly the limit once the 50 invisible characters are gone: not cut.
		const padded = `${"\u200B".repeat(50)}${"x".repeat(TOAST_TEXT_MAX)}`;
		expect(toastText(padded)).toBe("x".repeat(TOAST_TEXT_MAX));
		const longer = `\u202E${"x".repeat(TOAST_TEXT_MAX + 1)}`;
		expect(toastText(longer)).toBe(`${"x".repeat(TOAST_TEXT_MAX - 1)}…`);
		expect(toastText(`短\u202E文本`)).toBe("短文本");
		expect(toastText(undefined)).toBeUndefined();
	});

	it("every toast kind shows the cleaned title and description", () => {
		notifyError(DISGUISED, { description: HIDDEN });
		notifyWarning(DISGUISED, { description: HIDDEN });
		notifyInfo(DISGUISED, { description: HIDDEN });
		notifySuccess(DISGUISED, { description: HIDDEN });
		notifyAction(DISGUISED, {
			description: HIDDEN,
			actionLabel: "OK",
			onAction: () => {},
		});
		for (const fn of [h.error, h.warning, h.info, h.success, h.plain]) {
			const [title, opts] = fn.mock.calls.at(-1) as [
				string,
				{ description?: string },
			];
			expect(title).toBe("failed to open invoicefdp.exe");
			expect(opts.description).toBe("password expired");
		}
	});

	it("a plain Chinese error with emoji reaches the toast unchanged", () => {
		notifyError("导入失败：文件已存在 📄");
		expect(h.error.mock.calls.at(-1)?.[0]).toBe("导入失败：文件已存在 📄");
	});
});
