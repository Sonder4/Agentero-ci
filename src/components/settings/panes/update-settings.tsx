import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import {
	SettingsGroup,
	SettingsRow,
} from "@/components/settings/settings-layout";
import { Button } from "@/components/ui/button";
import {
	Select,
	SelectContent,
	SelectItem,
	SelectTrigger,
	SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { patchSettings, settingsStore } from "@/lib/settings/react-store";
import {
	checkForUpdate,
	getUpdateSnapshot,
	installAvailableUpdate,
	subscribeUpdate,
} from "@/lib/update";

export function UpdateSettings() {
	const { t } = useTranslation("settings");
	const channel = useStore(settingsStore, (state) => state.updateChannel);
	const automatic = useStore(
		settingsStore,
		(state) => state.updateAutomatically,
	);
	const [update, setUpdate] = useState(getUpdateSnapshot);
	useEffect(() => subscribeUpdate(setUpdate), []);
	const busy = ["checking", "downloading", "verifying", "installing"].includes(
		update.phase,
	);
	const ready = update.phase === "ready" && update.channel === channel;
	const phase =
		update.channel === channel || update.phase === "unsupported"
			? update.phase
			: "idle";
	const progress = update.totalBytes
		? Math.min(
				100,
				Math.round((update.downloadedBytes / update.totalBytes) * 100),
			)
		: null;
	const statusText = [
		t(`about.update.status.${phase}`),
		phase === "error"
			? t(`about.update.errors.${update.error ?? "check"}`)
			: null,
		update.channel === channel && update.version ? `v${update.version}` : null,
	]
		.filter(Boolean)
		.join(" · ");
	return (
		<SettingsGroup>
			<SettingsRow label={t("about.update.channel")} htmlFor="update-channel">
				<Select
					value={channel}
					onValueChange={(value) =>
						patchSettings({
							updateChannel: value === "beta" ? "beta" : "stable",
						})
					}
				>
					<SelectTrigger
						id="update-channel"
						aria-label={t("about.update.channel")}
						size="sm"
						data-ui-action="settings.about.update.channel"
					>
						<SelectValue />
					</SelectTrigger>
					<SelectContent>
						<SelectItem
							value="stable"
							data-ui-action="settings.about.update.channel.stable"
						>
							{t("about.update.stable")}
						</SelectItem>
						<SelectItem
							value="beta"
							data-ui-action="settings.about.update.channel.beta"
						>
							{t("about.update.beta")}
						</SelectItem>
					</SelectContent>
				</Select>
			</SettingsRow>
			<SettingsRow
				label={t("about.update.automatically")}
				htmlFor="update-automatically"
			>
				<Switch
					id="update-automatically"
					data-ui-action="settings.about.update.automatic"
					checked={automatic}
					onCheckedChange={(value) =>
						patchSettings({ updateAutomatically: value })
					}
				/>
			</SettingsRow>
			<SettingsRow
				label={
					<span
						role="status"
						aria-live="polite"
						aria-atomic="true"
						aria-label={statusText}
						data-ui-action="settings.about.update.status"
					>
						{statusText}
					</span>
				}
			>
				<div className="flex flex-wrap gap-2">
					<Button
						variant="outline"
						size="sm"
						data-ui-action="settings.about.update.check"
						disabled={busy || phase === "unsupported"}
						onClick={() => void checkForUpdate()}
					>
						{t("about.update.check")}
					</Button>
					{ready && (
						<Button
							size="sm"
							data-ui-action="settings.about.update.install"
							onClick={() => void installAvailableUpdate()}
						>
							{t("about.update.restartInstall")}
						</Button>
					)}
				</div>
			</SettingsRow>
			{phase === "downloading" && (
				<div className="space-y-1 px-3.5 pb-3 text-xs text-muted-foreground">
					<progress
						aria-label={t("about.update.status.downloading")}
						className="w-full"
						max={100}
						value={progress ?? undefined}
					/>
					<span>
						{progress === null
							? `${Math.round(update.downloadedBytes / 1024 / 1024)} MB`
							: `${progress}%`}
					</span>
				</div>
			)}
			{ready && update.notes && (
				<div className="max-h-56 overflow-y-auto whitespace-pre-wrap border-t px-3.5 py-3 text-xs leading-relaxed">
					{update.notes}
				</div>
			)}
		</SettingsGroup>
	);
}
