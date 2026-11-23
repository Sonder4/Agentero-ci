import i18n from "@/i18n";
import { commands, events, type UpdateStatus } from "@/lib/core/bindings";
import { callResult } from "@/lib/core/ipc";
import { logger } from "@/lib/core/logger";
import { notifyError } from "@/lib/core/notify";
import { isMobileApp, isTauri } from "@/lib/core/tauri";
import { listenEventSafe } from "@/lib/core/tauri-events";
import { ensureSettingsLoaded, subscribeSettings } from "@/lib/settings/store";
import type { UpdateSnapshot } from "./types";

const supported = () => isTauri() && !isMobileApp() && !import.meta.env.DEV;
let snapshot: UpdateSnapshot = {
	revision: 0,
	channel: "stable",
	phase: supported() ? "idle" : "unsupported",
	version: null,
	notes: null,
	downloadedBytes: 0,
	totalBytes: null,
	error: null,
};
const listeners = new Set<(value: UpdateSnapshot) => void>();
let initialized = false;
let schedulerStarted = false;
let notifyBackgroundErrors = false;

function accept(next: UpdateStatus) {
	if (next.revision < snapshot.revision) return;
	const changed = next.revision > snapshot.revision;
	snapshot = next;
	for (const listener of listeners) listener(snapshot);
	if (changed && next.phase === "error" && notifyBackgroundErrors) {
		notifyError(
			i18n.t(`settings:about.update.errors.${next.error ?? "check"}`),
			{
				id: "app-update-error",
			},
		);
	}
}

function initialize() {
	if (initialized || !supported()) return;
	initialized = true;
	const stop = listenEventSafe(events.updaterStatus, accept);
	window.addEventListener("pagehide", stop, { once: true });
	void commands
		.appUpdateStatus()
		.then(accept)
		.catch((error: unknown) => {
			logger.warn("updater_status request failed", { error: String(error) });
		});
}

export function getUpdateSnapshot(): UpdateSnapshot {
	return snapshot;
}

export function subscribeUpdate(listener: (value: UpdateSnapshot) => void) {
	initialize();
	listeners.add(listener);
	listener(snapshot);
	return () => {
		listeners.delete(listener);
	};
}

export async function checkForUpdate({
	automatic = false,
} = {}): Promise<UpdateSnapshot> {
	if (!supported()) return snapshot;
	initialize();
	try {
		accept(await callResult(() => commands.appUpdateCheck(automatic)));
	} catch (error) {
		logger.warn("updater_check request failed", { error: String(error) });
		notifyError(i18n.t("settings:about.update.errors.check"), {
			id: "app-update-error",
		});
	}
	if (!automatic && snapshot.phase === "error" && !notifyBackgroundErrors) {
		notifyError(
			i18n.t(`settings:about.update.errors.${snapshot.error ?? "check"}`),
			{
				id: "app-update-error",
			},
		);
	}
	return snapshot;
}

export async function installAvailableUpdate(): Promise<UpdateSnapshot> {
	if (!supported()) return snapshot;
	try {
		accept(await callResult(() => commands.appUpdateInstall()));
	} catch (error) {
		logger.warn("updater_install request failed", { error: String(error) });
		notifyError(i18n.t("settings:about.update.errors.install"), {
			id: "app-update-error",
		});
	}
	if (snapshot.phase === "error" && !notifyBackgroundErrors) {
		notifyError(i18n.t("settings:about.update.errors.install"), {
			id: "app-update-error",
		});
	}
	return snapshot;
}

/** Called after the main window boot. The first request waits twenty seconds. */
export function startAutomaticUpdates() {
	if (schedulerStarted || !supported()) return;
	schedulerStarted = true;
	notifyBackgroundErrors = true;
	let stopped = false;
	let timer: ReturnType<typeof setTimeout>;
	let selected: "stable" | "beta" = "stable";
	let enabled = true;
	const firstCheckAt = Date.now() + 20_000;
	const schedule = (delay: number) => {
		clearTimeout(timer);
		timer = setTimeout(
			() => void run(),
			Math.max(delay, firstCheckAt - Date.now()),
		);
	};
	const run = async () => {
		if (stopped) return;
		const settings = await ensureSettingsLoaded();
		const requested = settings.updateChannel;
		selected = settings.updateChannel;
		enabled = settings.updateAutomatically;
		if (settings.updateAutomatically) await checkForUpdate({ automatic: true });
		if (!stopped) {
			const latest = await ensureSettingsLoaded();
			schedule(
				latest.updateAutomatically && latest.updateChannel !== requested
					? 1000
					: 24 * 60 * 60 * 1000,
			);
		}
	};
	const stopSettings = subscribeSettings((settings) => {
		if (
			selected !== settings.updateChannel ||
			enabled !== settings.updateAutomatically
		) {
			selected = settings.updateChannel;
			enabled = settings.updateAutomatically;
			if (settings.updateAutomatically) schedule(1000);
		}
	});
	const stopStatus = subscribeUpdate((status) => {
		if (
			enabled &&
			status.revision > 0 &&
			status.phase === "idle" &&
			status.channel === selected
		) {
			schedule(1000);
		}
	});
	schedule(20_000);
	window.addEventListener(
		"pagehide",
		() => {
			stopped = true;
			clearTimeout(timer);
			stopSettings();
			stopStatus();
		},
		{ once: true },
	);
}
