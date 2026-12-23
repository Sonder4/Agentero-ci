/**
 * Drop build output that cargo will never read again.
 *
 * Cargo names every artifact after its inputs and keeps the old ones. When
 * Cargo.lock or the compiler changes, all of our crates get new names and are
 * rebuilt, while the previous copies (several GB, mostly incremental caches)
 * stay in target/. `scripts/tauri.mjs` calls this before each build.
 *
 * A new `.env` counts as well: the build scripts watch it only once it exists,
 * so our crates have to be rebuilt to pick it up.
 *
 * Installers in target/release/bundle are not touched.
 */
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const STAMP = ".agentero-build-inputs.json";
const ANDROID = "aarch64-linux-android";

export function cleanStaleOutput(root = ROOT) {
	const target = path.resolve(root, process.env.CARGO_TARGET_DIR || "target");
	if (!fs.existsSync(target)) return;
	const stamp = path.join(target, STAMP);
	const inputs = {
		compiler: execFileSync("rustc", ["-vV"], { cwd: root, encoding: "utf8" }),
		"Cargo.lock": createHash("sha256")
			.update(fs.readFileSync(path.join(root, "Cargo.lock")))
			.digest("hex"),
		".env": fs.existsSync(path.join(root, ".env")),
	};
	let previous = null;
	try {
		previous = JSON.parse(fs.readFileSync(stamp, "utf8"));
	} catch {
		// No stamp yet: nothing says the existing output is stale.
	}
	if (previous) {
		const changed = Object.keys(inputs).filter(
			(key) => previous[key] !== inputs[key],
		);
		if (!changed.length) return;
		const scopes = [
			// A new compiler also invalidates every dependency.
			changed.includes("compiler") ? ["--profile", "dev"] : ["--workspace"],
			["--workspace", "--release"],
		];
		if (fs.existsSync(path.join(target, ANDROID)))
			scopes.push(["--workspace", "--release", "--target", ANDROID]);
		console.log(
			`[clean-stale-output] ${changed.join(", ")} changed; removing old build output`,
		);
		// Explicit manifest: from the directory alone, cargo would search upwards
		// and could clean the checkout that contains this worktree.
		const manifest = path.join(root, "Cargo.toml");
		const cleaned = scopes.map((scope) =>
			spawnSync("cargo", ["clean", "--manifest-path", manifest, ...scope], {
				cwd: root,
				stdio: "inherit",
			}),
		);
		// Keep the old stamp so that the next build tries again.
		if (cleaned.some((result) => result.status !== 0)) return;
	}
	fs.writeFileSync(stamp, `${JSON.stringify(inputs, null, "\t")}\n`);
}
