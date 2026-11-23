import { execFileSync } from "node:child_process";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

// GitHub's latest endpoint excludes prereleases. The rolling release selects
// the highest published SemVer, even when an older release is published later.
export function parseVersion(tag) {
	const match =
		/^v?(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?$/.exec(
			tag,
		);
	if (!match) return null;
	const pre = match[4]?.split(".") ?? [];
	if (
		pre.some(
			(value) =>
				/^\d+$/.test(value) && value.length > 1 && value.startsWith("0"),
		)
	)
		return null;
	return { numbers: match.slice(1, 4).map(BigInt), pre };
}

export function compareVersions(left, right) {
	const a = parseVersion(left);
	const b = parseVersion(right);
	if (!a || !b) throw new Error("Invalid release SemVer");
	for (let i = 0; i < 3; i++) {
		if (a.numbers[i] !== b.numbers[i])
			return a.numbers[i] > b.numbers[i] ? 1 : -1;
	}
	if (a.pre.length === 0 || b.pre.length === 0) {
		return a.pre.length === b.pre.length ? 0 : a.pre.length === 0 ? 1 : -1;
	}
	for (let i = 0; i < Math.max(a.pre.length, b.pre.length); i++) {
		if (a.pre[i] === b.pre[i]) continue;
		if (a.pre[i] === undefined) return -1;
		if (b.pre[i] === undefined) return 1;
		const numericA = /^\d+$/.test(a.pre[i]);
		const numericB = /^\d+$/.test(b.pre[i]);
		if (numericA && numericB)
			return BigInt(a.pre[i]) > BigInt(b.pre[i]) ? 1 : -1;
		if (numericA !== numericB) return numericA ? -1 : 1;
		return a.pre[i] > b.pre[i] ? 1 : -1;
	}
	return 0;
}

export function selectRelease(releases) {
	const eligible = releases.filter(
		(release) =>
			!release.draft &&
			release.tag_name.startsWith("v") &&
			parseVersion(release.tag_name) &&
			release.assets.some((asset) => asset.name === "latest.json"),
	);
	eligible.sort((a, b) => compareVersions(b.tag_name, a.tag_name));
	return eligible[0];
}

async function main() {
	const repository = process.env.REPOSITORY;
	if (repository !== "Sonder4/Agentero-ci")
		throw new Error("Unexpected updater repository");
	const gh = (args) =>
		execFileSync("gh", args, {
			encoding: "utf8",
			stdio: ["ignore", "pipe", "inherit"],
		});
	const releases = JSON.parse(
		gh([
			"api",
			"--paginate",
			"--slurp",
			`repos/${repository}/releases?per_page=100`,
		]),
	).flat();
	const release = selectRelease(releases);
	if (!release) throw new Error("No published update manifest");
	const folder = await mkdtemp(join(tmpdir(), "agentero-beta-"));
	try {
		gh([
			"release",
			"download",
			release.tag_name,
			"--repo",
			repository,
			"--pattern",
			"latest.json",
			"--dir",
			folder,
		]);
		const file = join(folder, "latest.json");
		const manifest = JSON.parse(await readFile(file, "utf8"));
		if (manifest.version !== release.tag_name.slice(1))
			throw new Error("Manifest version differs from its release tag");
		const prefix = `https://github.com/${repository}/releases/download/${encodeURIComponent(release.tag_name)}/`;
		const platforms = Object.values(manifest.platforms ?? {});
		if (
			!platforms.length ||
			platforms.some(
				(entry) => !entry.signature || !entry.url.startsWith(prefix),
			)
		) {
			throw new Error("Manifest must contain signed release CDN assets");
		}
		if (!releases.some((entry) => entry.tag_name === "updater-beta")) {
			gh([
				"release",
				"create",
				"updater-beta",
				"--repo",
				repository,
				"--prerelease",
				"--latest=false",
				"--title",
				"Beta updater channel",
				"--notes",
				"Rolling update metadata. Packages remain in their versioned release.",
			]);
		}
		gh([
			"release",
			"upload",
			"updater-beta",
			file,
			"--repo",
			repository,
			"--clobber",
		]);
		console.log(`Beta channel now serves ${manifest.version}`);
	} finally {
		await rm(folder, { recursive: true, force: true });
	}
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
	main().catch((error) => {
		console.error(error.message);
		process.exit(1);
	});
}
