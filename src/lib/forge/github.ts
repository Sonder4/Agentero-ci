import { commands } from "@/lib/core/bindings";
import { callApi } from "@/lib/core/ipc";
import { applyExternalSettings, loadSettings } from "@/lib/settings/store";
import type { AppSettings } from "@/lib/settings/types";

export const githubAuthStatus = () =>
	callApi(() => commands.githubAuthStatus());
export const githubAuthTest = () => callApi(() => commands.githubAuthTest());
export async function githubAuthImportGh() {
	const account = await callApi(() => commands.githubAuthImportGh());
	const snapshot = await callApi(() => commands.settingsGet());
	applyExternalSettings(snapshot.settings as AppSettings);
	return account;
}

/** Only the masked Host response reaches the settings cache and its listeners. */
export async function saveGitHubToken(token: string): Promise<void> {
	const base = loadSettings();
	const saved = await callApi(() =>
		commands.settingsSet({ ...base, githubToken: token.trim() }, base),
	);
	applyExternalSettings(saved as AppSettings);
}
