/**
 * Implementation of scripts/build-all.mjs, the one entry point for every
 * Agentero package build. That file only calls `runCli`; everything here can
 * be imported by tests without parsing the command line or exiting.
 *
 *   node scripts/build-all.mjs                # Windows + Linux + Android APK (phone and tablet)
 *   node scripts/build-all.mjs --dry-run      # list what would be cleaned, delete nothing
 *   node scripts/build-all.mjs --clean-only   # clean stale build output, no build
 *   node scripts/build-all.mjs --platforms windows,android
 *   options: --wait <min> or --wait=<min>  wait for other builds to finish (default 0 = stop)
 *            --help  print this usage
 *
 * Rules (AGENTS.md「测试与验证」):
 * - Cargo uses CARGO_INCREMENTAL=0; profiles come from Cargo.toml.
 * - Finished packages go to artifacts/latest/ with version + commit in the name and a
 *   manifest.json. Only the newest set is kept; a failed build keeps the previous set.
 * - Cleanup only touches the build directories listed in CLEAN_ROOTS, never sources,
 *   tmp/, docs/, keys or user files, and never while another build is using them.
 */
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import fsp from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const TARGET = path.join(ROOT, "target");
// Only for the WSL build: Windows and Linux objects must not share a directory.
const WSL_TARGET = path.join(TARGET, "build-all-linux");
const PHONE_BUILD = path.join(ROOT, "src-tauri/gen/android/app/build");
const ARTIFACTS = path.join(ROOT, "artifacts");
const LATEST = path.join(ARTIFACTS, "latest");
const LOGS = path.join(ARTIFACTS, "logs");
const LOCK = path.join(ARTIFACTS, ".build-all.lock");
const WSL_DISTRO = process.env.AGENTERO_WSL_DISTRO || "Ubuntu-26.04";
const PLATFORMS = ["windows", "linux", "android"];
const MIN_FREE_GB = 15;

/** Uniform build parameters. Env only: Cargo.toml profiles stay as they are. */
const BUILD_ENV = {
	CARGO_TARGET_DIR: TARGET,
	CARGO_INCREMENTAL: "0",
	CARGO_TERM_COLOR: "never",
	GRADLE_OPTS: [
		process.env.GRADLE_OPTS,
		"-Dorg.gradle.daemon=false",
		"-Dkotlin.compiler.execution.strategy=in-process",
	]
		.filter(Boolean)
		.join(" "),
};

/** Directories this script may delete from (repo-relative). Nothing else. */
const CLEAN_ROOTS = [
	"target",
	// 退役 Flutter 平板的旧缓存，仅清理，不构建
	"tablet/target",
	"tablet/core/target",
	"tablet/app/build",
	"tablet/app/.dart_tool",
	"tablet/app/android/.gradle",
	"src-tauri/gen/android/app/build",
	"src-tauri/gen/android/.gradle",
	"dist",
	"artifacts/android",
	"artifacts/windows",
	"artifacts/linux",
	// 退役平板的最后一批 APK，保留不删；要删就手动删
	"artifacts/tablet",
	"artifacts/linux-mirror",
	"artifacts/logs",
];

const CLEAN_ITEMS = [
	// 退役 Flutter 平板的旧缓存，仅清理，不构建
	["tablet/target", "duplicate tablet Cargo target"],
	["tablet/core/target", "duplicate tablet core Cargo target"],
	[
		"tablet/app/build/agentero_tablet_core",
		"Cargokit output with its own Cargo target directory",
	],
	["tablet/app/build/native_assets", "Flutter native asset output"],
	["tablet/app/build/test_cache", "Flutter test cache"],
	["tablet/app/build/unit_test_assets", "Flutter test assets"],
	["tablet/app/build/jni", "Flutter JNI intermediates"],
	["tablet/app/build/mobile_scanner", "Flutter plugin intermediates"],
	[
		"tablet/app/build/shared_preferences_android",
		"Flutter plugin intermediates",
	],
	["tablet/app/.dart_tool", "Flutter tooling cache"],
	["tablet/app/android/.gradle", "tablet Gradle cache"],
	["src-tauri/gen/android/.gradle", "phone Gradle cache"],
	[
		"target/debug/incremental",
		"debug incremental cache from older build settings",
	],
	["target/release/incremental", "release incremental cache"],
	[
		"target/aarch64-linux-android/release/incremental",
		"Android release incremental cache",
	],
	["dist", "frontend output recreated by the next package build"],
	[
		"artifacts/linux-mirror",
		"Linux source mirror recreated by the next Linux build",
	],
];

// These directories can contain the only copy of an installer until publication succeeds.
const PACKAGE_DIRS = {
	windows: [
		"target/release/bundle/nsis",
		"target/release/bundle/msi",
		"artifacts/windows",
	],
	linux: [
		"target/release/bundle/deb",
		"target/release/bundle/appimage",
		// Native Linux builds used this whole directory before they moved to
		// target/release; with WSL its dependencies are still in use.
		process.platform === "linux"
			? "target/build-all-linux"
			: "target/build-all-linux/release/bundle",
		"artifacts/linux",
	],
	android: ["src-tauri/gen/android/app/build", "artifacts/android"],
};

// 退役 Flutter 平板的旧缓存，仅清理，不构建。The last tablet APKs may live only
// here, so they stay put until the user decides what happens to tablet/.
const RETIRED_TABLET_BUILD = "tablet/app/build";
const RETIRED_TABLET_PACKAGE_DIRS = [
	"tablet/app/build/app",
	"artifacts/tablet",
];

// ---------------------------------------------------------------------------
// CLI

/** Printed by --help and after a bad command line. */
export const USAGE = `Usage: node scripts/build-all.mjs [options]

  (no options)            build Windows + Linux + Android APK (phone and tablet)
  --dry-run               list what would be cleaned, delete nothing
  --clean-only            clean stale build output, no build
  --platforms <list>      comma-separated subset of windows,linux,android
  --wait <min>            wait up to <min> minutes for other builds (default 0 = stop)
                          (also --platforms=<list>, --wait=<min>)
  --help                  print this usage`;

/** A bad command line. `runCli` prints it with the usage and exits 1. */
export class UsageError extends Error {
	name = "UsageError";
}

/**
 * Parse the command line (without `node` and the script path). Throws
 * UsageError; never exits, so tests can call it.
 */
export function parseArgs(argv) {
	const usage = (message) => {
		throw new UsageError(message);
	};
	const parsed = new Map();
	for (let index = 0; index < argv.length; index++) {
		const arg = argv[index];
		if (arg === "--help" || arg === "-h") return { help: true };
		const eq = arg.indexOf("=");
		const name = arg.startsWith("--") && eq > 0 ? arg.slice(0, eq) : arg;
		if (parsed.has(name)) usage("duplicate option: " + name);
		if (["--dry-run", "--clean-only"].includes(name)) {
			if (name !== arg) usage(`${name} takes no value`);
			parsed.set(name, true);
		} else if (["--wait", "--platforms"].includes(name)) {
			const value = name !== arg ? arg.slice(eq + 1) : argv[++index];
			if (!value || value.startsWith("--"))
				usage(
					`missing value for ${name} (use ${name} <value> or ${name}=<value>)`,
				);
			parsed.set(name, value);
		} else usage("unknown option: " + arg);
	}
	if (parsed.has("--dry-run") && parsed.has("--clean-only"))
		usage(
			"--dry-run and --clean-only cannot be combined; --dry-run already lists what --clean-only would remove",
		);
	const waitMin = Number(parsed.get("--wait") ?? "0");
	if (!Number.isFinite(waitMin) || waitMin < 0)
		usage(
			"--wait must be a nonnegative number of minutes (--wait 5 or --wait=5)",
		);
	const selected = (parsed.get("--platforms") ?? PLATFORMS.join(","))
		.split(",")
		.map((value) => value.trim())
		.filter(Boolean);
	if (!selected.length || new Set(selected).size !== selected.length)
		usage("expected distinct platforms");
	for (const platform of selected) {
		if (platform === "tablet")
			usage(
				"the Flutter tablet build is retired; phones and tablets share one APK, use --platforms android",
			);
		if (!PLATFORMS.includes(platform)) usage(`unknown platform: ${platform}`);
	}
	return {
		dryRun: parsed.has("--dry-run"),
		cleanOnly: parsed.has("--clean-only"),
		waitMin,
		selected,
	};
}

function fail(message, code = 1) {
	console.error(`build-all: ${message}`);
	process.exit(code);
}
const log = (message) =>
	console.log(
		`[build-all ${new Date().toTimeString().slice(0, 8)}] ${message}`,
	);
const gb = (bytes) => `${(bytes / 2 ** 30).toFixed(1)}G`;
/** Repo-relative path with forward slashes, for messages. */
const rel = (target) => path.relative(ROOT, target).replaceAll("\\", "/");
/** Absolute path, for messages that tell the user what to move by hand. */
const abs = (target) => path.resolve(target);

// ---------------------------------------------------------------------------
// Safety

/** Left in artifacts/ by a run that stopped before or during publishing. */
const STAGING_DIR = /^\.staging-[\w-]+$/;
const PREVIOUS_DIR = /^\.previous-[\w-]+$/;
/** Written into a .staging-* whose packages were kept after a failed publish. */
const KEEP_MARKER = ".keep";

/** `target` is an artifacts/.staging-* directory or lies inside one. */
function inStagingDir(resolved, artifacts = ARTIFACTS) {
	const relative = path.relative(artifacts, resolved);
	if (!relative || path.isAbsolute(relative)) return false;
	const [first] = relative.split(path.sep);
	return first !== ".." && STAGING_DIR.test(first);
}

function inCleanRoots(target, root = ROOT) {
	const resolved = path.resolve(target);
	if (inStagingDir(resolved, path.join(root, "artifacts"))) return true;
	return CLEAN_ROOTS.some((cleanRoot) => {
		const base = path.join(root, cleanRoot);
		return resolved === base || resolved.startsWith(base + path.sep);
	});
}

/** Compare retained paths with either separator, folding case only on Windows. */
function pathKey(target) {
	const resolved = path.resolve(target.replaceAll("\\", path.sep));
	return process.platform === "win32" ? resolved.toLowerCase() : resolved;
}

/**
 * How `target` overlaps a retained directory: "same", "ancestor" (deleting
 * target would delete a retained directory), "descendant" (target lies inside
 * one), or null when it does not overlap any.
 */
export function isPreserved(target, preservedPaths) {
	const key = pathKey(target);
	for (const retained of preservedPaths) {
		const retainedKey = pathKey(retained);
		if (key === retainedKey) return "same";
		if (retainedKey.startsWith(key + path.sep)) return "ancestor";
		if (key.startsWith(retainedKey + path.sep)) return "descendant";
	}
	return null;
}

function assertLocalPath(target, root = ROOT) {
	const relative = path.relative(root, target);
	if (
		!relative ||
		path.isAbsolute(relative) ||
		relative.split(path.sep).includes("..")
	) {
		throw new Error("path outside the repository: " + target);
	}
	let ancestor = root;
	for (const part of relative.split(path.sep)) {
		ancestor = path.join(ancestor, part);
		const stat = fs.lstatSync(ancestor, { throwIfNoEntry: false });
		if (
			stat?.isSymbolicLink() ||
			(stat && path.relative(ancestor, fs.realpathSync(ancestor)))
		) {
			throw new Error("redirected build path: " + ancestor);
		}
	}
}

function freeBytes() {
	const stat = fs.statfsSync(ROOT);
	return stat.bavail * stat.bsize;
}

function processRows() {
	if (process.platform !== "win32") {
		const result = spawnSync("ps", ["-eo", "pid=,comm=,args="], {
			encoding: "utf8",
			timeout: 10_000,
		});
		if (result.status !== 0) throw new Error("could not inspect active builds");
		return result.stdout.split("\n").flatMap((line) => {
			const match = /^\s*(\d+)\s+(\S+)\s+(.*)$/.exec(line);
			return match
				? [
						{
							ProcessId: Number(match[1]),
							Name: match[2],
							CommandLine: match[3],
						},
					]
				: [];
		});
	}
	const query =
		"$ErrorActionPreference = 'Stop'; $rows = @(Get-CimInstance Win32_Process | " +
		"Where-Object { $_.Name -match '^(cargo|rustc|java|dart|flutter|gradle)' } | " +
		"Select-Object ProcessId,Name,CommandLine); ConvertTo-Json -InputObject $rows -Compress";
	const result = spawnSync(
		"powershell",
		["-NoProfile", "-NonInteractive", "-Command", query],
		{
			encoding: "utf8",
			timeout: 15_000,
			windowsHide: true,
		},
	);
	if (result.status !== 0)
		throw new Error("could not inspect active Windows builds");
	const rows = JSON.parse(result.stdout || "[]");
	return rows == null ? [] : Array.isArray(rows) ? rows : [rows];
}
const isGradleDaemon = (row) =>
	/^gradle/i.test(row.Name) ||
	(/^java/i.test(row.Name) &&
		(!row.CommandLine || /gradle|kotlin/i.test(row.CommandLine)));

/**
 * Other build processes, grouped by the directories they may be writing.
 * A quiet daemon can still be waiting on IO. Require it to exit before cleanup.
 */
function busyProcesses() {
	const busy = { rust: [], gradle: [], idleGradle: [], flutter: [], wsl: [] };
	for (const row of processRows()) {
		const name = String(row.Name).toLowerCase();
		const cmd = String(row.CommandLine ?? "");
		const entry = `${row.ProcessId} ${row.Name}`;
		if (name.startsWith("cargo") || name.startsWith("rustc"))
			busy.rust.push(entry);
		else if (isGradleDaemon(row)) {
			if (/GradleDaemon|KotlinCompileDaemon/i.test(cmd))
				busy.idleGradle.push(entry);
			else busy.gradle.push(entry);
		} else if (
			/^(dart|flutter)/.test(name) &&
			!/language-server|analysis_server/i.test(cmd)
		)
			busy.flutter.push(entry);
	}
	if (process.platform === "win32") {
		const wsl = spawnSync("wsl.exe", ["--list", "--running", "--quiet"], {
			timeout: 10_000,
			windowsHide: true,
		});
		if (wsl.error && wsl.error.code !== "ENOENT") throw wsl.error;
		const running = wsl.stdout
			?.toString("utf8")
			.replaceAll("\0", "")
			.replace(/^\uFEFF/, "")
			.split(/\r?\n/)
			.map((line) => line.trim());
		if (running?.includes(WSL_DISTRO)) {
			const probe = runWsl(
				"ps -eo pid=,comm= | awk '$2 ~ /^(cargo|rustc|tauri|gradle|java|flutter|dart)/ {print $1, $2}'",
				{ quiet: true },
			);
			if (!probe.ok) throw new Error("could not inspect active WSL builds");
			busy.wsl.push(...probe.stdout.trim().split("\n").filter(Boolean));
		}
	}
	return busy;
}

async function waitUntilIdle(areas, waitMin) {
	const deadline = Date.now() + waitMin * 60_000;
	for (;;) {
		const busy = busyProcesses();
		const hits = areas.flatMap((area) =>
			busy[area].map((entry) => `${area}: ${entry}`),
		);
		if (hits.length === 0) return;
		if (Date.now() >= deadline) {
			console.error("Other builds are using these directories:");
			for (const hit of hits) console.error(`  ${hit}`);
			fail(
				"stopped so their files are not deleted; retry later or pass --wait <minutes>",
				3,
			);
		}
		log(`waiting for ${hits.length} build process(es) to finish…`);
		await new Promise((resolve) => setTimeout(resolve, 30_000));
	}
}

function stopIdleGradleDaemons() {
	const busy = busyProcesses();
	const active = [...busy.rust, ...busy.gradle, ...busy.flutter, ...busy.wsl];
	if (active.length)
		throw new Error(
			"refusing Gradle cleanup while another build is active: " +
				active.join(", "),
		);
	if (!busy.idleGradle.length) return;
	const wrappers = [
		// 退役 Flutter 平板的旧缓存，仅清理，不构建
		path.join(
			ROOT,
			"tablet/app/android",
			process.platform === "win32" ? "gradlew.bat" : "gradlew",
		),
		path.join(
			ROOT,
			"src-tauri/gen/android",
			process.platform === "win32" ? "gradlew.bat" : "gradlew",
		),
	].filter(exists);
	const idle = new Set();
	for (const wrapper of wrappers) {
		const status = spawnSync(wrapper, ["--status"], {
			cwd: path.dirname(wrapper),
			encoding: "utf8",
			timeout: 20_000,
			windowsHide: true,
			shell: process.platform === "win32",
		});
		if (status.status !== 0 || /\bBUSY\b/.test(status.stdout)) {
			throw new Error(
				"Gradle status is unavailable or busy. Wait before cleaning build output.",
			);
		}
		for (const match of status.stdout.matchAll(/^\s*(\d+)\s+IDLE\b/gm))
			idle.add(match[1]);
	}
	if (busy.idleGradle.some((entry) => !idle.has(entry.split(" ")[0]))) {
		throw new Error(
			"Some Gradle or Kotlin daemons could not be confirmed idle. Stop them before cleanup.",
		);
	}
	for (const wrapper of wrappers) {
		const stopped = spawnSync(wrapper, ["--stop"], {
			cwd: path.dirname(wrapper),
			encoding: "utf8",
			timeout: 60_000,
			windowsHide: true,
			shell: process.platform === "win32",
		});
		if (stopped.status !== 0)
			throw new Error(
				"could not stop idle Gradle daemons for " +
					path.relative(ROOT, wrapper),
			);
	}
	if (Object.values(busyProcesses()).some((entries) => entries.length)) {
		throw new Error("Build processes remain active after Gradle stopped");
	}
}

function takeLock() {
	assertLocalPath(LOCK);
	fs.mkdirSync(ARTIFACTS, { recursive: true });
	for (let attempt = 1; ; attempt++) {
		try {
			fs.writeFileSync(LOCK, String(process.pid), { flag: "wx" });
			break;
		} catch (error) {
			if (error.code !== "EEXIST") throw error;
			const owner = lockOwner(LOCK);
			// Removed by its owner in the meantime: try once more.
			if (attempt === 1 && owner === null) continue;
			// Left by a run that was killed or interrupted: take it over.
			if (attempt === 1 && Number.isInteger(owner) && !pidAlive(owner)) {
				log(
					`taking over artifacts/.build-all.lock from pid ${owner}, which has exited`,
				);
				fs.rmSync(LOCK, { force: true });
				continue;
			}
			fail(
				`build-all lock is held by pid ${Number.isInteger(owner) ? owner : "?"}. ` +
					"Wait for that run to finish; if it has exited, remove artifacts/.build-all.lock and retry",
				3,
			);
		}
	}
	process.on("exit", () => {
		try {
			if (fs.readFileSync(LOCK, "utf8") === String(process.pid))
				fs.rmSync(LOCK);
		} catch {}
	});
	// Ctrl+C and kill do not run 'exit' handlers on their own; exit so the
	// lock is released. A staging directory left behind is removed by the
	// next run's cleanup.
	for (const signal of ["SIGINT", "SIGTERM"])
		process.on(signal, () => process.exit(130));
}

// ---------------------------------------------------------------------------
// Sizes and cleanup plan

async function sizeOf(target) {
	let total = 0;
	let stat;
	try {
		stat = await fsp.lstat(target);
	} catch {
		return 0;
	}
	if (stat.isSymbolicLink()) return 0;
	if (!stat.isDirectory()) return stat.size;
	const stack = [target];
	while (stack.length) {
		const dir = stack.pop();
		let entries;
		try {
			entries = await fsp.readdir(dir, { withFileTypes: true });
		} catch {
			continue;
		}
		for (const entry of entries) {
			const full = path.join(dir, entry.name);
			if (entry.isSymbolicLink()) continue;
			if (entry.isDirectory()) stack.push(full);
			else {
				try {
					total += (await fsp.lstat(full)).size;
				} catch {}
			}
		}
	}
	return total;
}

const exists = (target) => fs.existsSync(target);

/**
 * What a cleanup would remove (`items`), what it keeps for now
 * (`preserved`), and what only the user may remove (`interrupted`).
 * `root` and `pid` replace the repository root and this process (tests only).
 */
export async function cleanupPlan(
	publishedPlatforms = [],
	{ root = ROOT, pid = process.pid } = {},
) {
	const artifactsDir = path.join(root, "artifacts");
	const items = [];
	const preserved = [];
	const candidates = [...CLEAN_ITEMS];
	for (const [platform, dirs] of Object.entries(PACKAGE_DIRS)) {
		for (const relative of dirs) {
			if (publishedPlatforms.includes(platform)) {
				candidates.push([relative, "packages replaced in artifacts/latest"]);
			} else {
				const target = path.join(root, relative);
				assertLocalPath(target, root);
				preserved.push({
					path: target,
					reason: "may contain the previous installers",
					bytes: await sizeOf(target),
				});
			}
		}
	}
	for (const relative of RETIRED_TABLET_PACKAGE_DIRS) {
		const target = path.join(root, relative);
		assertLocalPath(target, root);
		preserved.push({
			path: target,
			reason: "last retired tablet APKs; kept, remove by hand",
			bytes: await sizeOf(target),
		});
	}
	const preservedPaths = preserved.map((item) => item.path);
	const seen = new Set();
	for (const [relative, reason] of candidates) {
		const target = path.join(root, relative);
		if (!inCleanRoots(target, root))
			throw new Error("cleanup path is not allowlisted: " + relative);
		const overlap = isPreserved(target, preservedPaths);
		if (overlap)
			throw new Error(
				`cleanup path overlaps a retained directory (${overlap}): ${relative}`,
			);
		assertLocalPath(target, root);
		items.push({ path: target, reason, bytes: await sizeOf(target) });
		seen.add(pathKey(target));
	}
	// 退役 Flutter 平板的旧缓存，仅清理，不构建
	const tabletBuild = path.join(root, RETIRED_TABLET_BUILD);
	if (exists(tabletBuild)) {
		assertLocalPath(tabletBuild, root);
		for (const entry of await fsp.readdir(tabletBuild, {
			withFileTypes: true,
		})) {
			const target = path.join(tabletBuild, entry.name);
			if (entry.isSymbolicLink() || seen.has(pathKey(target))) continue;
			const overlap = isPreserved(target, preservedPaths);
			// tablet/app/build/app (retained APKs) is a direct child of this
			// directory, so listing it here is expected; any other overlap is not.
			if (overlap === "same") continue;
			if (overlap)
				throw new Error(
					`cleanup path overlaps a retained directory (${overlap}): ${target}`,
				);
			if (!inCleanRoots(target, root))
				throw new Error("cleanup path is not allowlisted: " + target);
			assertLocalPath(target, root);
			items.push({
				path: target,
				reason: "generated Flutter/Gradle output: " + entry.name,
				bytes: await sizeOf(target),
			});
			seen.add(pathKey(target));
		}
	}
	// Directories left in artifacts/ by a run that stopped before or during
	// publishing. A .staging-* is removed only while no other build-all holds
	// the lock (it may be that run's staging), and never when its .previous-*
	// twin exists: then a rollback failed and the two hold the only copies of
	// the new and the old packages, or when it carries a .keep marker: a
	// failed publish kept the new packages there for the user. .previous-*
	// is never removed here; it may be the only copy of the previous packages.
	const interrupted = [];
	if (exists(artifactsDir)) {
		assertLocalPath(artifactsDir, root);
		const otherRun = lockHeldByOther({
			lock: path.join(artifactsDir, ".build-all.lock"),
			pid,
		});
		for (const entry of await fsp.readdir(artifactsDir, {
			withFileTypes: true,
		})) {
			if (!entry.isDirectory()) continue;
			const target = path.join(artifactsDir, entry.name);
			if (PREVIOUS_DIR.test(entry.name)) {
				interrupted.push({
					path: target,
					reason:
						"previous packages left by an interrupted publish; may be the only copy, remove by hand",
					bytes: await sizeOf(target),
				});
				continue;
			}
			if (!STAGING_DIR.test(entry.name) || otherRun) continue;
			if (exists(path.join(target, KEEP_MARKER))) {
				interrupted.push({
					path: target,
					reason:
						"new packages kept after a failed publish; rename to artifacts/latest or delete by hand",
					bytes: await sizeOf(target),
				});
				continue;
			}
			const runId = entry.name.slice(".staging-".length);
			if (exists(path.join(artifactsDir, `.previous-${runId}`))) {
				interrupted.push({
					path: target,
					reason:
						"new packages of a publish whose rollback failed; handle by hand",
					bytes: await sizeOf(target),
				});
				continue;
			}
			const overlap = isPreserved(target, preservedPaths);
			if (overlap)
				throw new Error(
					`cleanup path overlaps a retained directory (${overlap}): ${target}`,
				);
			if (!inCleanRoots(target, root))
				throw new Error("cleanup path is not allowlisted: " + target);
			assertLocalPath(target, root);
			items.push({
				path: target,
				reason: "staging left by an interrupted build",
				bytes: await sizeOf(target),
			});
		}
	}
	return { items, preserved, interrupted };
}

/** pid written in `lock`: null without a lock file, NaN when unreadable. */
function lockOwner(lock) {
	let text;
	try {
		text = fs.readFileSync(lock, "utf8");
	} catch (error) {
		return error.code === "ENOENT" ? null : Number.NaN;
	}
	const pid = Number(text.trim());
	return Number.isInteger(pid) && pid > 0 ? pid : Number.NaN;
}

/** The process exists (EPERM: it exists but belongs to someone else). */
export function pidAlive(pid) {
	try {
		process.kill(pid, 0);
		return true;
	} catch (error) {
		return error.code === "EPERM";
	}
}

/**
 * Another live build-all run holds the lock. A lock whose process has exited
 * does not count; an unreadable one does. `lock` and `pid` are for tests.
 */
export function lockHeldByOther({ lock = LOCK, pid = process.pid } = {}) {
	const owner = lockOwner(lock);
	if (owner === null || owner === pid) return false;
	return Number.isNaN(owner) || pidAlive(owner);
}

async function applyPlan(items) {
	let freed = 0;
	for (const item of items) {
		if (!item.bytes) continue;
		for (const target of item.paths ?? [item.path]) {
			if (!inCleanRoots(target))
				throw new Error("cleanup path is not allowlisted: " + target);
			try {
				const stat = await fsp.lstat(target);
				if (stat.isSymbolicLink())
					throw new Error("refusing linked cleanup path: " + target);
				assertLocalPath(target);
				await fsp.rm(target, { recursive: true, force: false, maxRetries: 3 });
			} catch (error) {
				log(
					`could not remove ${path.relative(ROOT, target)}: ${error.message}`,
				);
				throw error;
			}
		}
		freed += item.bytes;
		log(
			`removed ${gb(item.bytes).padStart(7)}  ${path.relative(ROOT, item.path)}  (${item.reason})`,
		);
	}
	return freed;
}

function printPlan(items, title) {
	console.log(`\n${title}`);
	let total = 0;
	for (const item of items.sort((a, b) => b.bytes - a.bytes)) {
		total += item.bytes;
		console.log(
			`  ${gb(item.bytes).padStart(7)}  ${path.relative(ROOT, item.path).replaceAll("\\", "/")}  — ${item.reason}`,
		);
	}
	console.log(`  ${gb(total).padStart(7)}  total`);
	return total;
}

// ---------------------------------------------------------------------------
// Process helpers

function run(command, args, { cwd = ROOT, env = {}, logFile } = {}) {
	return new Promise((resolve, reject) => {
		log(`$ ${command} ${args.join(" ")}`);
		const child = spawn(command, args, {
			cwd,
			env: { ...process.env, ...BUILD_ENV, ...env },
			shell: process.platform === "win32",
			stdio: ["ignore", "pipe", "pipe"],
		});
		const out = logFile ? fs.createWriteStream(logFile, { flags: "a" }) : null;
		child.on("error", reject);
		out?.on("error", reject);
		const tail = [];
		const onData = (chunk) => {
			out?.write(chunk);
			for (const line of chunk.toString().split(/\r?\n/)) {
				if (!line) continue;
				tail.push(line);
				if (tail.length > 40) tail.shift();
			}
		};
		child.stdout.on("data", onData);
		child.stderr.on("data", onData);
		child.on("close", (code) => {
			out?.end();
			resolve({ ok: code === 0, code, tail });
		});
	});
}

function runWsl(script, { quiet = false } = {}) {
	// --exec: hand the script to bash untouched (with `--` the default shell re-parses it first).
	const result = spawnSync(
		"wsl.exe",
		["-d", WSL_DISTRO, "--exec", "bash", "-lc", script],
		{
			encoding: "utf8",
			maxBuffer: 64 * 1024 * 1024,
		},
	);
	const stdout = (result.stdout || "").replace(/\r/g, "");
	if (!quiet && result.status !== 0)
		console.error((result.stderr || "").slice(-4000));
	return { ok: result.status === 0, stdout, stderr: result.stderr || "" };
}

const winToWsl = (value) =>
	value
		.replace(/^([A-Za-z]):[\\/]/, (_, drive) => `/mnt/${drive.toLowerCase()}/`)
		.replaceAll("\\", "/");

function git(args) {
	const result = spawnSync("git", args, { cwd: ROOT, encoding: "utf8" });
	if (result.status !== 0) throw new Error("git " + args[0] + " failed");
	return result.stdout.trimEnd();
}

async function sha256(file) {
	const hash = createHash("sha256");
	for await (const chunk of fs.createReadStream(file)) hash.update(chunk);
	return hash.digest("hex");
}

// ---------------------------------------------------------------------------
// Signing (secrets only via env or files outside the repo; never printed)

function androidKeystore() {
	const file =
		process.env.AGENTERO_ANDROID_KEYSTORE || "D:/keys/agentero-android.jks";
	const ready =
		exists(file) &&
		process.env.AGENTERO_ANDROID_KEYSTORE_PASSWORD &&
		process.env.AGENTERO_ANDROID_KEY_ALIAS;
	return ready ? file : null;
}

function apksigner() {
	const sdk =
		process.env.ANDROID_HOME ||
		process.env.ANDROID_SDK_ROOT ||
		"E:/Android/SDK";
	const tools = path.join(sdk, "build-tools");
	if (!exists(tools)) return null;
	const versions = fs.readdirSync(tools).sort().reverse();
	for (const version of versions) {
		const bin = path.join(
			tools,
			version,
			process.platform === "win32" ? "apksigner.bat" : "apksigner",
		);
		if (exists(bin)) return bin;
	}
	return null;
}

async function signApk(apk, logFile) {
	const keystore = androidKeystore();
	const signer = apksigner();
	if (!keystore || !signer) return "unsigned-or-debug-key";
	const args = [
		"sign",
		"--ks",
		keystore,
		"--ks-pass",
		"env:AGENTERO_ANDROID_KEYSTORE_PASSWORD",
		"--ks-key-alias",
		process.env.AGENTERO_ANDROID_KEY_ALIAS,
	];
	if (process.env.AGENTERO_ANDROID_KEY_PASSWORD)
		args.push("--key-pass", "env:AGENTERO_ANDROID_KEY_PASSWORD");
	args.push(apk);
	const result = await run(signer, args, { logFile });
	if (!result.ok) throw new Error(`apksigner failed for ${path.basename(apk)}`);
	return "release-key";
}

function updaterEnv() {
	if (process.env.TAURI_SIGNING_PRIVATE_KEY) return { env: {}, updater: true };
	const file =
		process.env.AGENTERO_UPDATER_KEY || "D:/keys/agentero-updater.key";
	if (exists(file))
		return { env: { TAURI_SIGNING_PRIVATE_KEY: file }, updater: true };
	return { env: {}, updater: false };
}
const NO_UPDATER = [
	"--config",
	JSON.stringify({ bundle: { createUpdaterArtifacts: false } }),
];

// ---------------------------------------------------------------------------
// Builds. Each returns [{ platform, file }] in the staging dir.

async function buildWindows(ctx) {
	const { env, updater } = updaterEnv();
	const embedding = await run(
		"node",
		["scripts/prepare-embedding-runtime.mjs"],
		{
			logFile: ctx.log("windows"),
		},
	);
	if (!embedding.ok) throw buildError("windows", embedding);
	const args = [
		"tauri",
		"build",
		"--bundles",
		"nsis",
		"--config",
		"src-tauri/tauri.embedding.windows-x64.json",
		...(updater ? [] : NO_UPDATER),
	];
	const result = await run("pnpm", args, { env, logFile: ctx.log("windows") });
	if (!result.ok) throw buildError("windows", result);
	const dir = path.join(TARGET, "release/bundle/nsis");
	const setup = fs
		.readdirSync(dir)
		.find((name) => name.endsWith("-setup.exe") && name.includes(ctx.version));
	if (!setup) throw new Error("windows: NSIS installer not found");
	const out = [
		stage(
			ctx,
			path.join(dir, setup),
			`Agentero_${ctx.tag}_windows-x64-setup.exe`,
			"windows",
		),
	];
	if (exists(path.join(dir, `${setup}.sig`)))
		out.push(
			stage(
				ctx,
				path.join(dir, `${setup}.sig`),
				`Agentero_${ctx.tag}_windows-x64-setup.exe.sig`,
				"windows",
			),
		);
	return out;
}

async function buildLinux(ctx) {
	if (process.platform === "linux") return buildLinuxNative(ctx);
	if (process.platform !== "win32")
		throw new Error("linux: build on Linux or on Windows with WSL");
	const tools = runWsl(
		"for t in cargo pnpm node tar; do command -v $t >/dev/null || echo missing:$t; done",
		{ quiet: true },
	);
	const missing = tools.stdout
		.split("\n")
		.filter((line) => line.startsWith("missing:"));
	if (!tools.ok || missing.length)
		throw new Error(
			`linux: WSL ${WSL_DISTRO} lacks ${missing.join(", ") || "a working shell"}`,
		);
	// Exactly the current working tree: tracked + untracked-not-ignored files.
	const list = path.join(ctx.staging, "linux-files.txt");
	const listed = spawnSync(
		"git",
		["ls-files", "-z", "-co", "--exclude-standard"],
		{ cwd: ROOT },
	);
	if (listed.status !== 0)
		throw new Error("linux: could not list the working tree");
	fs.writeFileSync(list, listed.stdout);
	const mirror = path.join(ARTIFACTS, "linux-mirror");
	if (!inCleanRoots(mirror))
		throw new Error("Linux mirror is outside the cleanup allowlist");
	assertLocalPath(mirror);
	if (exists(mirror)) await fsp.rm(mirror, { recursive: true, force: false });
	fs.mkdirSync(mirror, { recursive: true });
	const mirrorWsl = winToWsl(mirror);
	assertLocalPath(WSL_TARGET);
	const targetWsl = winToWsl(WSL_TARGET);
	const { updater } = updaterEnv();
	const config = updater
		? ""
		: `--config '${JSON.stringify({ bundle: { createUpdaterArtifacts: false } })}'`;
	const script = `
set -euo pipefail
B="${mirrorWsl}"; mkdir -p "$B/src" "$B/out"
find "$B/src" -mindepth 1 -maxdepth 1 ! -name node_modules -exec rm -rf {} +
tar -C "${winToWsl(ROOT)}" --null -T "${winToWsl(list)}" -cf - | tar -C "$B/src" -xf -
cd "$B/src"
export CARGO_TARGET_DIR="${targetWsl}" CARGO_INCREMENTAL=0
pnpm install --frozen-lockfile
pnpm tauri build --bundles deb,appimage ${config}
rm -rf "$B/out"/*; cp "$CARGO_TARGET_DIR"/release/bundle/deb/*.deb "$CARGO_TARGET_DIR"/release/bundle/appimage/*.AppImage "$B/out"/
ls "$B/out"`;
	const logFile = ctx.log("linux");
	log(
		"$ wsl: sync working tree → ~/agentero-build/src, pnpm tauri build --bundles deb,appimage",
	);
	const result = runWsl(script);
	fs.writeFileSync(logFile, result.stdout + result.stderr);
	if (!result.ok)
		throw new Error(
			`linux build failed (log: ${path.relative(ROOT, logFile)})`,
		);
	const outDir = mirrorWsl + "/out";
	const files = runWsl(`ls "${outDir}"`, { quiet: true })
		.stdout.split("\n")
		.filter(Boolean);
	const staged = [];
	for (const name of files) {
		const ext = name.endsWith(".deb")
			? "linux-amd64.deb"
			: "linux-x86_64.AppImage";
		const dest = path.join(ctx.staging, `Agentero_${ctx.tag}_${ext}`);
		const copy = runWsl(`cp "${outDir}/${name}" "${winToWsl(dest)}"`);
		if (!copy.ok) throw new Error(`linux: could not copy ${name}`);
		staged.push({ platform: "linux", file: dest });
	}
	if (!staged.length) throw new Error("linux: no bundles produced");
	return staged;
}

async function buildLinuxNative(ctx) {
	const arch = { x64: ["amd64", "x86_64"], arm64: ["arm64", "aarch64"] }[
		process.arch
	];
	if (!arch)
		throw new Error(`linux: unsupported host architecture ${process.arch}`);
	const { env: signingEnv, updater } = updaterEnv();
	const options = {
		env: signingEnv,
		logFile: ctx.log("linux"),
	};
	const install = await run("pnpm", ["install", "--frozen-lockfile"], options);
	if (!install.ok) throw buildError("linux dependencies", install);
	const result = await run(
		"pnpm",
		[
			"tauri",
			"build",
			"--bundles",
			"deb,appimage",
			...(updater ? [] : NO_UPDATER),
		],
		options,
	);
	if (!result.ok) throw buildError("linux", result);
	return [
		["deb", ".deb", arch[0]],
		["appimage", ".AppImage", arch[1]],
	].map(([bundle, extension, targetArch]) => {
		const dir = path.join(TARGET, "release", "bundle", bundle);
		const files = fs
			.readdirSync(dir)
			.filter(
				(name) => name.includes(`_${ctx.version}_`) && name.endsWith(extension),
			);
		if (files.length !== 1)
			throw new Error(
				`linux: expected one ${extension} for version ${ctx.version}`,
			);
		return stage(
			ctx,
			path.join(dir, files[0]),
			`Agentero_${ctx.tag}_linux-${targetArch}${extension}`,
			"linux",
		);
	});
}

async function buildAndroid(ctx) {
	const result = await run(
		"pnpm",
		["tauri", "android", "build", "--apk", "--target", "aarch64"],
		{
			logFile: ctx.log("android"),
		},
	);
	if (!result.ok) throw buildError("android", result);
	return stageAndroidApk(
		ctx,
		path.join(PHONE_BUILD, "outputs/apk/universal/release"),
	);
}

export async function stageAndroidApk(ctx, releaseDir) {
	// Signed and unsigned APKs can coexist after switching signing settings.
	const names = [
		"app-universal-release.apk",
		"app-universal-release-unsigned.apk",
	];
	const metadata = path.join(releaseDir, "output-metadata.json");
	let candidates = names.filter((name) => exists(path.join(releaseDir, name)));
	if (exists(metadata)) {
		const { elements } = JSON.parse(fs.readFileSync(metadata, "utf8"));
		if (elements?.length !== 1 || elements[0]?.versionName !== ctx.version)
			throw new Error("android: unexpected APK version or output count");
		candidates = candidates.filter((name) => name === elements[0].outputFile);
	}
	if (candidates.length !== 1)
		throw new Error("android: expected one universal release APK");
	const dest = stage(
		ctx,
		path.join(releaseDir, candidates[0]),
		`Agentero_${ctx.tag}_android-arm64.apk`,
		"android",
	);
	dest.signing = await signApk(dest.file, ctx.log("android"));
	return [dest];
}

function buildError(platform, result) {
	return new Error(
		`${platform} build failed (exit ${result.code}):\n    ${result.tail.slice(-12).join("\n    ")}`,
	);
}

function stage(ctx, source, name, platform) {
	const file = path.join(ctx.staging, name);
	fs.copyFileSync(source, file);
	return { platform, file };
}

// ---------------------------------------------------------------------------
// Promote

/**
 * Entries of the previous manifest that carry over: platforms this script
 * still builds but did not rebuild this run. Entries of a retired platform
 * (tablet) are dropped; its last APKs stay in RETIRED_TABLET_PACKAGE_DIRS.
 */
export function keptArtifacts(previous, selected, platforms = PLATFORMS) {
	const kept = [];
	for (const item of previous.artifacts ?? []) {
		if (selected.includes(item.platform)) continue;
		if (!platforms.includes(item.platform)) {
			log(
				`dropping ${item.file ?? "?"} from artifacts/latest: platform ${item.platform} is no longer built`,
			);
			continue;
		}
		kept.push(item);
	}
	return kept;
}
/** Windows reports a file held open by antivirus, indexing, adb or Explorer as one of these. */
const RETRYABLE_FS_CODES = new Set(["EPERM", "EBUSY", "EACCES", "ENOTEMPTY"]);
const PROMOTE_ATTEMPTS = 5;
const PROMOTE_RETRY_MS = 300;

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/**
 * Run `action` up to `attempts` times while it fails with a lock-style error
 * (EPERM, EBUSY, …). Any other error, or the last failure, is thrown as is.
 */
export async function withRetry(
	action,
	{ attempts = PROMOTE_ATTEMPTS, delayMs = PROMOTE_RETRY_MS } = {},
) {
	for (let attempt = 1; ; attempt++) {
		try {
			return await action();
		} catch (error) {
			if (attempt >= attempts || !RETRYABLE_FS_CODES.has(error?.code))
				throw error;
			await sleep(delayMs);
		}
	}
}

/**
 * Publishing failed at the directory swap. `keepStaging` tells main not to
 * delete the staging directory: it holds the only copy of the new packages.
 * `code` is "latest-busy" (artifacts/latest could not be moved aside; it is
 * unchanged), "restored" (the swap failed and the previous set was put back),
 * "rollback-failed" (artifacts/latest is gone; the new set is in `staging`,
 * the previous one in `previous`), or "copy-failed" (a kept package could
 * not be copied out of artifacts/latest, which is unchanged). `cause` is the
 * original error. `staging` carries a .keep marker, so cleanup lists it for
 * the user instead of removing it.
 */
/** Mark `staging` as kept for the user; see KEEP_MARKER. */
function markKept(staging, message) {
	try {
		fs.writeFileSync(path.join(staging, KEEP_MARKER), `${message}\n`);
	} catch (error) {
		log(
			`warning: could not mark ${abs(staging)} as kept (${error.message}); move it out of ${rel(ARTIFACTS)} before the next run`,
		);
	}
}

export class PromoteError extends Error {
	name = "PromoteError";
	keepStaging = true;
	constructor(code, message, { staging, previous = null, cause }) {
		super(message, { cause });
		this.code = code;
		this.staging = staging;
		this.previous = previous;
	}
}

/**
 * Copy the carried-over packages into `staging`, write its manifest, and swap
 * it in as `latest`. Returns the new manifest's artifact list.
 *
 * An unreadable previous manifest, or an entry with a bad file name, is a
 * warning: those packages are not carried over. A kept package that stays
 * locked while copying, and a failed swap, throw PromoteError and leave
 * `staging` in place. Any other failure before the swap is thrown as is;
 * the caller may remove `staging` then. Removing
 * the previous set after a successful swap is best effort: a failure there is
 * a warning, because `latest` already holds the new packages.
 *
 * `io` replaces the rename/rm/copyFile calls and the retry delay (tests only).
 */
export async function promote(
	{
		staging,
		latest,
		selected,
		outputs,
		version,
		commit,
		dirtyFiles,
		buildStart,
		runId,
	},
	io = {},
) {
	const rename = io.rename ?? fsp.rename;
	const remove = io.rm ?? fsp.rm;
	const copyFile = io.copyFile ?? fsp.copyFile;
	const retry = { delayMs: io.retryDelayMs ?? PROMOTE_RETRY_MS };
	const previousManifest = path.join(latest, "manifest.json");
	let previous = { artifacts: [] };
	if (exists(previousManifest)) {
		try {
			const parsed = JSON.parse(fs.readFileSync(previousManifest, "utf8"));
			if (!Array.isArray(parsed?.artifacts))
				throw new Error("it has no artifacts list");
			previous = {
				artifacts: parsed.artifacts.filter(
					(item) => item && typeof item === "object",
				),
			};
		} catch (error) {
			log(
				`warning: ${rel(previousManifest)} is unreadable (${error.message}); no previous packages are carried over`,
			);
		}
	}
	/** PromoteError that keeps `staging`, marked for the user. */
	const keep = (code, message, extra = {}) => {
		markKept(staging, message);
		return new PromoteError(code, message, { staging, ...extra });
	};
	const kept = [];
	for (const item of keptArtifacts(previous, selected)) {
		if (
			typeof item.file !== "string" ||
			!item.file ||
			path.win32.basename(item.file) !== item.file ||
			item.file === "." ||
			item.file === ".."
		) {
			log(
				`warning: invalid filename ${JSON.stringify(item.file)} in ${rel(previousManifest)}; dropped from the new manifest`,
			);
			continue;
		}
		const source = path.join(latest, item.file);
		assertLocalPath(source);
		if (!exists(source)) {
			log(
				`warning: ${item.file} is listed in artifacts/latest/manifest.json but missing; dropped from the new manifest`,
			);
			continue;
		}
		try {
			await withRetry(
				() => copyFile(source, path.join(staging, item.file)),
				retry,
			);
		} catch (error) {
			throw keep(
				"copy-failed",
				`could not copy ${item.file} out of ${rel(latest)} (${error.code ?? error.message}); ${rel(latest)} is unchanged. ` +
					`The new packages are kept in ${abs(staging)} (no manifest yet). Close the program holding ${item.file} ` +
					"(adb install, Explorer, an open installer) and build again; then delete that directory",
				{ cause: error },
			);
		}
		kept.push(item);
	}
	const artifacts = [...kept];
	for (const output of outputs) {
		artifacts.push({
			platform: output.platform,
			file: path.basename(output.file),
			bytes: fs.statSync(output.file).size,
			sha256: await sha256(output.file),
			signing: output.signing ?? null,
			commit,
			dirty: dirtyFiles.length > 0,
			builtAt: new Date(buildStart).toISOString(),
		});
	}
	const manifest = {
		version,
		commit,
		dirty: dirtyFiles.length > 0,
		uncommittedFiles: dirtyFiles.map((line) => line.slice(3)),
		builtAt: new Date(buildStart).toISOString(),
		host: os.hostname(),
		params: { ...BUILD_ENV, CARGO_TARGET_DIR: "target" },
		artifacts,
	};
	fs.writeFileSync(
		path.join(staging, "manifest.json"),
		`${JSON.stringify(manifest, null, 2)}\n`,
	);
	fs.rmSync(path.join(staging, "linux-files.txt"), { force: true });
	const old = path.join(path.dirname(latest), `.previous-${runId}`);
	assertLocalPath(old);
	const hadLatest = exists(latest);
	const byHand = hadLatest
		? `to publish them by hand, move ${abs(latest)} away and rename ${abs(staging)} to ${abs(latest)}`
		: `to publish them by hand, rename ${abs(staging)} to ${abs(latest)}`;
	if (hadLatest) {
		try {
			await withRetry(() => rename(latest, old), retry);
		} catch (error) {
			throw keep(
				"latest-busy",
				`could not move ${rel(latest)} aside (${error.code ?? error.message}); it still holds the previous packages. ` +
					`The new packages are kept in ${abs(staging)}. Close programs using ${rel(latest)} ` +
					`(adb install, Explorer, an open installer), then ${byHand}`,
				{ cause: error },
			);
		}
	}
	try {
		await withRetry(() => rename(staging, latest), retry);
	} catch (error) {
		if (!hadLatest) {
			throw keep(
				"restored",
				`could not publish ${rel(staging)} as ${rel(latest)} (${error.code ?? error.message}); ` +
					`the new packages are kept in ${abs(staging)}; ${byHand}`,
				{ cause: error },
			);
		}
		try {
			await withRetry(() => rename(old, latest), retry);
		} catch (rollbackError) {
			throw keep(
				"rollback-failed",
				`could not publish ${rel(staging)} (${error.code ?? error.message}) and could not restore ${rel(latest)} ` +
					`(${rollbackError.code ?? rollbackError.message}). New packages are in ${abs(staging)}, ` +
					`previous packages are in ${abs(old)}; rename one of them to ${abs(latest)} by hand`,
				{ previous: old, cause: error },
			);
		}
		throw keep(
			"restored",
			`could not publish ${rel(staging)} as ${rel(latest)} (${error.code ?? error.message}); ` +
				`${rel(latest)} still holds the previous packages and the new ones are kept in ${abs(staging)}; ${byHand}`,
			{ cause: error },
		);
	}
	if (hadLatest) {
		try {
			await remove(old, { recursive: true, force: false, maxRetries: 3 });
		} catch (error) {
			log(
				`warning: published, but the previous packages stay in ${rel(old)} (${error.code ?? error.message}); remove it by hand`,
			);
		}
	}
	return artifacts;
}

// ---------------------------------------------------------------------------
// Main

/** Stack of `error` and of every error in its `cause` chain. */
export function formatError(error) {
	const parts = [];
	for (let current = error; current; current = current.cause) {
		parts.push(current.stack || current.message || String(current));
		if (!(current instanceof Error)) break;
	}
	return parts.join("\nCaused by: ");
}

export async function main({ dryRun, cleanOnly, waitMin, selected }) {
	const commit = git(["rev-parse", "HEAD"]);
	const dirtyFiles = git(["status", "--porcelain"]).split("\n").filter(Boolean);
	const version = JSON.parse(
		fs.readFileSync(path.join(ROOT, "package.json"), "utf8"),
	).version;
	const commitTag = `${commit.slice(0, 9)}${dirtyFiles.length ? "-dirty" : ""}`;

	console.log(`repo      ${ROOT}`);
	console.log(
		`commit    ${commit}${dirtyFiles.length ? `  (+${dirtyFiles.length} uncommitted changes)` : ""}`,
	);
	console.log(`free      ${gb(freeBytes())} on ${path.parse(ROOT).root}`);
	console.log(
		`params    ${Object.entries(BUILD_ENV)
			.map(
				([key, value]) =>
					`${key}=${key === "CARGO_TARGET_DIR" ? "target" : value}`,
			)
			.join(" ")}`,
	);

	if (dryRun) {
		if (lockHeldByOther()) {
			const owner = lockOwner(LOCK);
			console.log(`lock held by pid ${Number.isInteger(owner) ? owner : "?"}`);
		}
		const busy = busyProcesses();
		for (const [area, entries] of Object.entries(busy)) {
			for (const entry of entries) console.log(`busy      ${area}: ${entry}`);
		}
		const { items, preserved, interrupted } = await cleanupPlan();
		const total = printPlan(items, "Would remove (dry run, nothing deleted):");
		printPlan(
			preserved.filter((item) => item.bytes > 0),
			"Retained until replacement packages are published:",
		);
		console.log(
			"  After a successful build, the old directories of the rebuilt platforms are removed too.\n" +
				"  The retired tablet directories are never removed by this script; delete them by hand.",
		);
		if (interrupted.length) {
			printPlan(
				interrupted,
				"Left by an interrupted publish (never removed automatically; check and delete by hand):",
			);
		}
		console.log(
			`\nfree now ${gb(freeBytes())}, after cleanup ≈ ${gb(freeBytes() + total)}`,
		);
		return;
	}

	takeLock();
	const areas = ["rust", "gradle", "flutter", "wsl"];
	await waitUntilIdle(areas, waitMin);
	assertLocalPath(TARGET);

	if (cleanOnly) {
		stopIdleGradleDaemons();
		const { items } = await cleanupPlan();
		const freed = await applyPlan(items);
		log(`freed ${gb(freed)}, free now ${gb(freeBytes())}`);
		return;
	}

	// Disk guard: clean first when low, stop when still low.
	const minFree = MIN_FREE_GB * 2 ** 30;
	if (freeBytes() < minFree) {
		log(
			`only ${gb(freeBytes())} free (< ${MIN_FREE_GB}G): cleaning before the build`,
		);
		stopIdleGradleDaemons();
		const { items } = await cleanupPlan();
		await applyPlan(items);
		if (freeBytes() < minFree)
			fail(
				`still only ${gb(freeBytes())} free after cleanup; free space and retry`,
				4,
			);
	}

	const buildStart = Date.now();
	const runId = new Date(buildStart).toISOString().replace(/[:.]/g, "-");
	const staging = path.join(ARTIFACTS, `.staging-${runId}`);
	const logDir = path.join(LOGS, runId);
	assertLocalPath(staging);
	assertLocalPath(logDir);
	assertLocalPath(LATEST);
	fs.mkdirSync(staging, { recursive: true });
	fs.mkdirSync(logDir, { recursive: true });
	const ctx = {
		version,
		commitTag,
		tag: `${version}_${commitTag}`,
		staging,
		log: (platform) => path.join(logDir, `${platform}.log`),
	};

	const builders = {
		windows: buildWindows,
		linux: buildLinux,
		android: buildAndroid,
	};
	const outputs = [];
	const failures = [];
	for (const platform of PLATFORMS.filter((value) =>
		selected.includes(value),
	)) {
		try {
			log(`building ${platform}`);
			outputs.push(...(await builders[platform](ctx)));
		} catch (error) {
			failures.push(`${platform}: ${error.message}`);
			log(`FAILED ${platform}`);
		}
	}

	if (failures.length) {
		await fsp.rm(staging, { recursive: true, force: true });
		console.error(
			`\nBuild failed; artifacts/latest still holds the previous packages.\n  ${failures.join("\n  ")}`,
		);
		console.error(`Logs: ${path.relative(ROOT, logDir)}`);
		process.exit(2);
	}

	// Promote. A failure before the directory swap removes the staging
	// directory; artifacts/latest is untouched then. A failed swap keeps it
	// (PromoteError): it may hold the only copy of the new packages.
	let artifacts;
	try {
		artifacts = await promote({
			staging,
			latest: LATEST,
			selected,
			outputs,
			version,
			commit,
			dirtyFiles,
			buildStart,
			runId,
		});
	} catch (error) {
		if (error instanceof PromoteError && error.keepStaging) {
			console.error(`\nPublishing failed: ${error.message}`);
			if (error.previous)
				console.error(
					`New packages are in ${rel(error.staging)}, previous packages are in ${rel(error.previous)}; handle them by hand.`,
				);
		} else {
			await fsp.rm(staging, { recursive: true, force: true });
		}
		throw error;
	}
	// Published. Old logs are best effort from here on.
	try {
		for (const dir of fs.readdirSync(LOGS)) {
			if (dir === runId || !/^\d{4}-\d{2}-\d{2}T[\d-]+Z$/.test(dir)) continue;
			const target = path.join(LOGS, dir);
			try {
				assertLocalPath(target);
				await fsp.rm(target, { recursive: true, force: false, maxRetries: 3 });
			} catch (error) {
				log(
					`warning: could not remove old log ${rel(target)} (${error.message}); the next run tries again`,
				);
			}
		}
	} catch (error) {
		log(`warning: could not list ${rel(LOGS)} (${error.message})`);
	}
	log(
		`packages in artifacts/latest:\n  ${artifacts.map((item) => `${item.file}  ${gb(item.bytes)}`).join("\n  ")}`,
	);

	// Clean what this build no longer needs.
	await waitUntilIdle(areas, waitMin);
	stopIdleGradleDaemons();
	const { items } = await cleanupPlan(selected);
	const freed = await applyPlan(items);
	log(`cleanup freed ${gb(freed)}, free now ${gb(freeBytes())}`);
}

/**
 * Command-line entry: parse `argv` (without node and the script path), run
 * main, and exit non-zero on any failure. scripts/build-all.mjs calls only
 * this, so the script runs the same from a junction, subst drive, symlink,
 * or any drive-letter case.
 */
export function runCli(argv) {
	let options;
	try {
		options = parseArgs(argv);
	} catch (error) {
		if (error instanceof UsageError) {
			console.error(`build-all: ${error.message}\n\n${USAGE}`);
			process.exit(1);
		}
		throw error;
	}
	if (options.help) {
		console.log(USAGE);
		return;
	}
	return main(options).catch((error) => fail(formatError(error)));
}
