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
	automatic: false,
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

function publish(next: UpdateSnapshot) {
	if (
		next.phase !== snapshot.phase ||
		next.channel !== snapshot.channel ||
		next.version !== snapshot.version
	) {
		logger.info(
			`updater_status channel=${next.channel} version=${next.version ?? "unknown"} automatic=${next.automatic} outcome=${next.phase}`,
		);
	}
	snapshot = next;
	for (const listener of listeners) listener(snapshot);
}

function notifyFailure(failure: UpdateStatus["error"]) {
	notifyError(i18n.t(`settings:about.update.errors.${failure ?? "check"}`), {
		id: "app-update-error",
	});
}

function requestFailed(operation: "check" | "install", automatic = false) {
	logger.warn(
		`updater_${operation} channel=${snapshot.channel} version=${snapshot.version ?? "unknown"} outcome=ipc_error`,
		{ reason: "other" },
	);
	// Keep the Host revision: a local transport failure must not mask its next event.
	publish({ ...snapshot, phase: "error", error: operation, automatic });
	if (!automatic) notifyFailure(operation);
}

function accept(next: UpdateStatus) {
	if (next.revision < snapshot.revision) return;
	const changed = next.revision > snapshot.revision;
	publish(next);
	if (changed && next.phase === "error" && !next.automatic) {
		notifyFailure(next.error);
	}
}

function initialize() {
	if (initialized || !supported()) return;
	initialized = true;
	const stop = listenEventSafe(events.updaterStatus, accept);
	window.addEventListener("pagehide", stop, { once: true });
	const initial = snapshot;
	void commands
		.appUpdateStatus()
		.then((status) => {
			// A slow initial read must not overwrite a newer event or manual request.
			if (snapshot === initial) accept(status);
		})
		.catch(() => {
			logger.warn("updater_status outcome=ipc_error reason=other");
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
	if (
		!["checking", "downloading", "verifying", "installing"].includes(
			snapshot.phase,
		)
	) {
		publish({ ...snapshot, phase: "checking", error: null, automatic });
	}
	try {
		accept(await callResult(() => commands.appUpdateCheck(automatic)));
	} catch {
		requestFailed("check", automatic);
	}
	return snapshot;
}

export async function installAvailableUpdate(): Promise<UpdateSnapshot> {
	if (!supported()) return snapshot;
	try {
		accept(await callResult(() => commands.appUpdateInstall()));
	} catch {
		requestFailed("install");
	}
	return snapshot;
}

/** Called after the main window boot. The first request waits twenty seconds. */
export function startAutomaticUpdates() {
	if (schedulerStarted || !supported()) return;
	schedulerStarted = true;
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
