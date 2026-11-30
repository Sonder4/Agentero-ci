import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import {
	buildReport,
	MAX_REPORT_LINES,
	parseNdjson,
	summarizePhases,
	summarizeRun,
} from "./summarize.mjs";

const meta = {
	playbook: "chat-sites",
	buildCommit: "abc1234",
	repoCommit: "abc1234",
	startedAt: "2026-01-01T00:00:00Z",
	endedAt: "2026-01-01T00:05:00Z",
	freeBeforeGB: 24.5,
	freeAfterGB: 24.1,
};

function step(phase, name, result, evidence = "") {
	return { phase, step: name, result, attempts: 1, ms: 10, evidence };
}

test("parseNdjson skips blank lines and reports malformed ones", () => {
	const { records, errors } = parseNdjson('{"a":1}\r\n\n not json\n{"b":2}\n');
	assert.deepEqual(records, [{ a: 1 }, { b: 2 }]);
	assert.deepEqual(errors, [3]);
});

test("a phase fails when any step fails and unknown results count as FAIL", () => {
	const phases = summarizePhases([
		step("sites", "a", "PASS"),
		step("sites", "b", "weird"),
		step("quote", "c", "skip"),
	]);
	assert.deepEqual(phases, [
		{ phase: "sites", PASS: 1, FAIL: 1, SKIP: 0, verdict: "FAIL" },
		{ phase: "quote", PASS: 0, FAIL: 0, SKIP: 1, verdict: "SKIP" },
	]);
});

test("report lists only failed or skipped steps and the disk delta", () => {
	const { lines, failed } = buildReport(meta, [
		step("sites", "claude", "PASS"),
		step("sites", "gemini", "FAIL", "pressed=false"),
	]);
	assert.equal(failed, true);
	const text = lines.join("\n");
	assert.match(text, /Build commit: abc1234/);
	assert.match(text, /24\.5G -> 24\.1G \(-0\.4G\)/);
	assert.match(text, /- FAIL sites\/gemini: pressed=false/);
	assert.doesNotMatch(text, /sites\/claude/);
});

test("report is capped at the line limit and escapes table pipes", () => {
	const records = Array.from({ length: 80 }, (_, i) =>
		step(`p|${i}`, "s", "FAIL", "x\ny"),
	);
	const { lines } = buildReport(meta, records);
	assert.equal(lines.length, MAX_REPORT_LINES);
	assert.match(lines.at(-1), /more lines; see results\.ndjson/);
	assert.ok(lines.some((line) => line.startsWith("| p\\|0 |")));
	assert.ok(lines.every((line) => !line.includes("\n")));
});

test("unknown disk values do not break the report", () => {
	const { lines, failed } = buildReport({}, []);
	assert.equal(failed, false);
	assert.ok(lines.includes("- Free disk: unknown"));
});

test("summarizeRun reads BOM-prefixed files and tolerates missing results", () => {
	const dir = mkdtempSync(join(tmpdir(), "agentero-acceptance-"));
	try {
		writeFileSync(join(dir, "meta.json"), `\uFEFF${JSON.stringify(meta)}`);
		const empty = summarizeRun(dir);
		assert.equal(empty.failed, false);
		writeFileSync(
			join(dir, "results.ndjson"),
			`\uFEFF${JSON.stringify(step("sites", "a", "FAIL", "e"))}\n`,
		);
		const report = summarizeRun(dir);
		assert.equal(report.failed, true);
		assert.match(
			readFileSync(join(dir, "report.md"), "utf8"),
			/FAIL sites\/a: e/,
		);
	} finally {
		rmSync(dir, { recursive: true, force: true });
	}
});
