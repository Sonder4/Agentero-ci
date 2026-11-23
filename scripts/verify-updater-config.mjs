import { readFile } from "node:fs/promises";

const config = JSON.parse(await readFile("src-tauri/tauri.conf.json", "utf8"));
const keyText = Buffer.from(config.plugins.updater.pubkey, "base64").toString(
	"utf8",
);
const key = Buffer.from(keyText.split(/\r?\n/)[1] ?? "", "base64");
if (
	key.length !== 42 ||
	key.toString("ascii", 0, 2) !== "Ed" ||
	key.readBigUInt64LE(2) === 0x78cefdb1b9790cbdn
) {
	throw new Error(
		"Configure the fork-owned updater public key before publishing",
	);
}
if (
	!config.bundle.createUpdaterArtifacts ||
	!config.plugins.updater.requireSignedVersion
) {
	throw new Error(
		"Updater artifacts and signed-version verification must be enabled",
	);
}
