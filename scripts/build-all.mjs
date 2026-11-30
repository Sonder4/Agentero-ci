#!/usr/bin/env node
/**
 * One entry point for every Agentero package build.
 *
 *   node scripts/build-all.mjs                # Windows + Linux + Android APK (phone and tablet)
 *   node scripts/build-all.mjs --dry-run      # list what would be cleaned, delete nothing
 *   node scripts/build-all.mjs --clean-only   # clean stale build output, no build
 *   node scripts/build-all.mjs --platforms windows,android
 *   options: --wait <min> or --wait=<min>  wait for other builds to finish (default 0 = stop)
 *            --help  print this usage
 *
 * The implementation lives in build-all-lib.mjs so tests can import it. This
 * file only runs it, with no "am I the main module" check: such a check
 * compares the invoked path with the resolved one and silently did nothing
 * under a junction, subst drive or symlink.
 */
import { runCli } from "./build-all-lib.mjs";

await runCli(process.argv.slice(2));
