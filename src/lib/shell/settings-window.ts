/**
 * Native settings window control (single instance; `?window=settings` route).
 */

import { createStore } from "zustand/vanilla";
import i18n from "@/i18n";
import { commands } from "@/lib/core/bindings";
import { notifyError, notifyInfo } from "@/lib/core/notify";
import { isTabletWorkspace, isTauri } from "@/lib/core/tauri";
import { getVaultPath } from "@/lib/vault/store";
import { isPhoneShell, settingsSectionOnThisDevice } from "./settings-sections";
import { setSettingsOpenState, uiStore } from "./ui-store";

export const tabletSettings = createStore<{ section: string | null }>(() => ({
	section: null,
}));

export async function openSettingsWindow(section?: string): Promise<void> {
	if (!isTauri()) return;
	if (isPhoneShell()) {
		// No settings screen on the phone: a native settings window would
		// leave `settingsOpen` set with nothing on screen to clear it.
		notifyInfo(i18n.t("app:tabletSettings.onComputer"), {
			id: "tablet-settings-on-computer",
		});
		return;
	}
	if (isTabletWorkspace()) {
		// Agent, layout, … are set on the paired computer. Opening
		// the sheet would land on Appearance, which reads as a broken button.
		if (section && !settingsSectionOnThisDevice(section)) {
			notifyInfo(i18n.t("app:tabletSettings.onComputer"), {
				id: "tablet-settings-on-computer",
			});
			return;
		}
		tabletSettings.setState({ section: section ?? "appearance" });
		setSettingsOpenState(true);
		return;
	}
	try {
		const res = await commands.settingsWindowOpen(
			section ?? null,
			getVaultPath(),
		);
		if (res.status === "error") {
			notifyError(res.error);
			return;
		}
		setSettingsOpenState(true);
	} catch (e) {
		notifyError(String(e));
	}
}

/**
 * "Open settings" action for a toast, or none when this device cannot show
 * that section (the tablet's desktop-only sections live on the computer).
 */
export function settingsToastAction(
	section: string,
	label: string,
): { label: string; onClick: () => void; uiAction: string } | undefined {
	if (!settingsSectionOnThisDevice(section)) return undefined;
	return {
		label,
		onClick: () => void openSettingsWindow(section),
		uiAction: `settings.toast.open.${section}`,
	};
}

/**
 * Click handler for an "open settings" button, or none when this device
 * cannot show that section; leave the button out then.
 */
export function settingsOpener(section: string): (() => void) | undefined {
	if (!settingsSectionOnThisDevice(section)) return undefined;
	return () => void openSettingsWindow(section);
}

export function closeSettingsWindow(): void {
	if (!isTauri()) return;
	if (isTabletWorkspace()) {
		tabletSettings.setState({ section: null });
		setSettingsOpenState(false);
		return;
	}
	void (async () => {
		try {
			const { WebviewWindow } = await import("@tauri-apps/api/webviewWindow");
			const win = await WebviewWindow.getByLabel("settings");
			await win?.close();
		} catch {
			// ignore
		}
	})();
}

export function toggleSettingsWindow(): void {
	if (uiStore.getState().settingsOpen) closeSettingsWindow();
	else openSettingsWindow();
}
