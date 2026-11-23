import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { Button } from "@/components/ui/button";
import { settingsStore } from "@/lib/settings/react-store";
import {
	getUpdateSnapshot,
	installAvailableUpdate,
	subscribeUpdate,
} from "@/lib/update";

export function UpdatePrompt() {
	const { t } = useTranslation("settings");
	const channel = useStore(settingsStore, (state) => state.updateChannel);
	const [update, setUpdate] = useState(getUpdateSnapshot);
	const [dismissed, setDismissed] = useState<string>();
	useEffect(() => subscribeUpdate(setUpdate), []);
	const id = `${update.channel}/${update.version}`;
	if (
		update.phase !== "ready" ||
		channel !== update.channel ||
		dismissed === id
	)
		return null;
	return (
		<aside
			role="status"
			aria-label={t("about.update.toastTitle", { version: update.version })}
			className="fixed bottom-5 right-5 z-[100] w-[min(24rem,calc(100vw-2.5rem))] space-y-3 rounded-xl border bg-background p-4 shadow-lg"
		>
			<p className="font-semibold text-sm">
				{t("about.update.toastTitle", { version: update.version })}
			</p>
			{update.notes && (
				<p className="max-h-48 overflow-auto whitespace-pre-wrap text-sm text-muted-foreground">
					{update.notes}
				</p>
			)}
			<div className="flex flex-wrap gap-2">
				<Button
					size="sm"
					data-ui-action="update.prompt.install"
					onClick={() => void installAvailableUpdate()}
				>
					{t("about.update.restartInstall")}
				</Button>
				<Button
					size="sm"
					variant="ghost"
					data-ui-action="update.prompt.later"
					onClick={() => setDismissed(id)}
				>
					{t("about.update.later")}
				</Button>
			</div>
		</aside>
	);
}
