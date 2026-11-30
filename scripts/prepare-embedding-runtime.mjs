import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import {
	access,
	mkdir,
	mkdtemp,
	rename,
	rm,
	writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const version = "b11474";
const licenseDigest =
	"94f29bbed6a22c35b992c5c6ebf0e7c92f13b836b90f36f461c9cf2f0f1d010d";
const assets = {
	cpu: "5a39102a1b27d75ab8a9d777c6cf2ce373c468265dc1797a2566dec085501a95",
	vulkan: "b3632a0615f200d89ba45526065fa298f462dc40cc8a214e058c7b30153fc869",
};
const root = fileURLToPath(
	new URL("../src-tauri/embedding-runtime/", import.meta.url),
);

async function verify(file, digest) {
	const hash = createHash("sha256");
	for await (const chunk of createReadStream(file)) hash.update(chunk);
	if (hash.digest("hex") !== digest)
		throw new Error(`Checksum mismatch for ${path.basename(file)}`);
}

function download(url, destination) {
	execFileSync(
		"curl.exe",
		[
			"--fail",
			"--location",
			"--silent",
			"--show-error",
			"--retry",
			"2",
			"--max-time",
			"180",
			"--output",
			destination,
			url,
		],
		{ stdio: "inherit", windowsHide: true },
	);
}

async function stage(backend, digest) {
	const destination = path.join(root, version, backend);
	const stamp = path.join(destination, digest);
	try {
		await access(path.join(destination, "llama-server.exe"));
		await verify(path.join(destination, "LICENSE"), licenseDigest);
		await access(stamp);
		return;
	} catch {
		// Publish a new tree only after the pinned archive has been verified.
	}
	const name = `llama-${version}-bin-win-${backend}-x64.zip`;
	const scratch = await mkdtemp(path.join(tmpdir(), "agentero-llama-"));
	try {
		const archive = path.join(scratch, name);
		download(
			`https://github.com/ggml-org/llama.cpp/releases/download/${version}/${name}`,
			archive,
		);
		await verify(archive, digest);
		const staging = await mkdtemp(path.join(root, version, `.${backend}-`));
		try {
			execFileSync("tar.exe", ["-xf", archive, "-C", staging], {
				stdio: "inherit",
				windowsHide: true,
			});
			await access(path.join(staging, "llama-server.exe"));
			const license = path.join(staging, "LICENSE");
			download(
				`https://raw.githubusercontent.com/ggml-org/llama.cpp/${version}/LICENSE`,
				license,
			);
			await verify(license, licenseDigest);
			await writeFile(path.join(staging, digest), "");
			await rename(staging, destination);
		} finally {
			await rm(staging, { recursive: true, force: true });
		}
	} finally {
		await rm(scratch, { recursive: true, force: true });
	}
}

if (process.platform !== "win32" || process.arch !== "x64") {
	throw new Error(
		"The bundled embedding runtime currently targets Windows x64.",
	);
}
await mkdir(path.join(root, version), { recursive: true });
for (const [backend, digest] of Object.entries(assets))
	await stage(backend, digest);
