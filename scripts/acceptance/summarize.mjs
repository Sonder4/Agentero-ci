#!/usr/bin/env node
// Renders an acceptance run directory into report.md.
//
// Input (written by the PowerShell scripts next to this file):
//   meta.json        build commit, playbook, disk before/after, timestamps
//   results.ndjson   one {phase, step, result, attempts, ms, evidence} per line
// Output:
//   report.md        at most 40 lines, printed to stdout as well
// Exit code: 0 when no step FAILed, 1 when at least one did, 2 on bad input.

import { readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const MAX_REPORT_LINES = 40;
const RESULTS = ["PASS", "FAIL", "SKIP"];

/** Parses NDJSON text; blank lines are ignored, malformed lines are reported. */
export function parseNdjson(text) {
	const records = [];
	const errors = [];
	text.split(/\r?\n/).forEach((line, index) => {
		const trimmed = line.trim();
		if (!trimmed) return;
		try {
			records.push(JSON.parse(trimmed));
		} catch {
			errors.push(index + 1);
		}
	});
	return { records, errors };
}

function normalizeResult(value) {
	const upper = String(value ?? "").toUpperCase();
	return RESULTS.includes(upper) ? upper : "FAIL";
}

function oneLine(value, max = 160) {
	const text = String(value ?? "")
		.replace(/\s+/g, " ")
		.trim();
	return text.length > max ? `${text.slice(0, max - 1)}\u2026` : text;
}

function cell(value) {
	return oneLine(value).replace(/\|/g, "\\|");
}

function formatDisk(meta) {
	const before = Number(meta.freeBeforeGB);
	const after = Number(meta.freeAfterGB);
	if (!Number.isFinite(before) || !Number.isFinite(after)) return "unknown";
	const delta = Math.round((after - before) * 10) / 10;
	const sign = delta > 0 ? "+" : "";
	return `${before}G -> ${after}G (${sign}${delta}G)`;
}

/** Counts results per phase; a phase fails when any of its steps fails. */
export function summarizePhases(records) {
	const phases = new Map();
	for (const record of records) {
		const name = oneLine(record.phase || "unknown", 60);
		const result = normalizeResult(record.result);
		const entry = phases.get(name) ?? { PASS: 0, FAIL: 0, SKIP: 0 };
		entry[result] += 1;
		phases.set(name, entry);
	}
	return [...phases.entries()].map(([phase, counts]) => ({
		phase,
		...counts,
		verdict: counts.FAIL > 0 ? "FAIL" : counts.PASS > 0 ? "PASS" : "SKIP",
	}));
}

/**
 * Builds the report lines. FAIL and SKIP steps are listed with evidence;
 * PASS steps only count towards their phase. Output is capped at
 * MAX_REPORT_LINES, with the last line saying how many items were cut.
 */
export function buildReport(meta, records, parseErrors = []) {
	const phases = summarizePhases(records);
	const totals = { PASS: 0, FAIL: 0, SKIP: 0 };
	for (const phase of phases) {
		totals.PASS += phase.PASS;
		totals.FAIL += phase.FAIL;
		totals.SKIP += phase.SKIP;
	}
	const head = [
		`# Acceptance run: ${oneLine(meta.playbook || "unknown", 60)}`,
		"",
		`- Build commit: ${oneLine(meta.buildCommit || "unknown", 40)}; repo HEAD: ${oneLine(meta.repoCommit || "unknown", 40)}`,
		`- Started ${oneLine(meta.startedAt || "?", 40)}, ended ${oneLine(meta.endedAt || "?", 40)}`,
		`- Free disk: ${formatDisk(meta)}`,
		`- Steps: ${totals.PASS} PASS, ${totals.FAIL} FAIL, ${totals.SKIP} SKIP`,
	];
	if (parseErrors.length > 0) {
		head.push(`- Unreadable result lines: ${parseErrors.join(", ")}`);
	}
	head.push(
		"",
		"| Phase | Verdict | PASS | FAIL | SKIP |",
		"|---|---|---|---|---|",
	);
	const phaseRows = phases.map(
		(p) =>
			`| ${cell(p.phase)} | ${p.verdict} | ${p.PASS} | ${p.FAIL} | ${p.SKIP} |`,
	);
	const detailRows = records
		.filter((r) => normalizeResult(r.result) !== "PASS")
		.map(
			(r) =>
				`- ${normalizeResult(r.result)} ${oneLine(r.phase, 40)}/${oneLine(r.step, 40)}: ${oneLine(r.evidence) || "no evidence"}`,
		);
	const body = [...phaseRows];
	if (detailRows.length > 0)
		body.push("", "Failed or skipped steps:", ...detailRows);

	const lines = [...head, ...body];
	if (lines.length > MAX_REPORT_LINES) {
		const kept = lines.slice(0, MAX_REPORT_LINES - 1);
		kept.push(
			`- ... ${lines.length - kept.length} more lines; see results.ndjson`,
		);
		return { lines: kept, failed: totals.FAIL > 0 };
	}
	return { lines, failed: totals.FAIL > 0 };
}

export function summarizeRun(dir) {
	const meta = JSON.parse(
		readFileSync(join(dir, "meta.json"), "utf8").replace(/^\uFEFF/, ""),
	);
	let text = "";
	try {
		text = readFileSync(join(dir, "results.ndjson"), "utf8").replace(
			/^\uFEFF/,
			"",
		);
	} catch (error) {
		if (error?.code !== "ENOENT") throw error;
	}
	const { records, errors } = parseNdjson(text);
	const report = buildReport(meta, records, errors);
	writeFileSync(join(dir, "report.md"), `${report.lines.join("\n")}\n`, "utf8");
	return report;
}

const isMain =
	process.argv[1] &&
	resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
	const dir = process.argv[2];
	if (!dir) {
		console.error("usage: node summarize.mjs <run-dir>");
		process.exit(2);
	}
	try {
		const report = summarizeRun(dir);
		console.log(report.lines.join("\n"));
		process.exit(report.failed ? 1 : 0);
	} catch (error) {
		console.error(
			`summarize: ${error instanceof Error ? error.message : String(error)}`,
		);
		process.exit(2);
	}
}
