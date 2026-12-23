/**
 * `pnpm tauri …`: the Tauri CLI, plus what our builds need.
 *
 * - Old output of our crates is removed when Cargo.lock or the compiler changed.
 * - Phones load the app as a static (iOS) or shared (Android) library, which
 *   `crates/agentero-mobile` builds. Tauri asks cargo for the `agentero`
 *   package only, so phone builds select that crate too. Gradle and Xcode call
 *   back through `pnpm tauri` and reuse the arguments of the outer command.
 */
import { cleanStaleOutput } from "./clean-stale-output.mjs";

const PHONE_CRATE = ["-p", "agentero-mobile"];
const [first, second] = process.argv.slice(2);
const phone = first === "android" || first === "ios";

if (["build", "dev", "run"].includes(phone ? second : first)) {
	cleanStaleOutput();
	if (phone) {
		const cargoArgs = process.argv.indexOf("--");
		if (cargoArgs < 0) process.argv.push("--", ...PHONE_CRATE);
		else process.argv.splice(cargoArgs + 1, 0, ...PHONE_CRATE);
	}
}
if (phone) {
	// Phone libraries have never been link-time optimized: cargo skips LTO for a
	// lib that is also an rlib. Keep it off so their binaries stay the same.
	process.env.CARGO_PROFILE_RELEASE_LTO ??= "off";
}

await import("@tauri-apps/cli/tauri.js");
