import { lazy, Suspense } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import type { SettingsSection } from "@/components/settings/types";
import { Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { patchSettings, settingsStore } from "@/lib/settings/react-store";
import {
	closeSettingsWindow,
	tabletSettings,
} from "@/lib/shell/settings-window";

const SettingsContent = lazy(() =>
	import("./settings-content").then((module) => ({
		default: module.SettingsContent,
	})),
);

export function TabletSettings() {
	const { t } = useTranslation("mobile");
	const section = useStore(tabletSettings, (state) => state.section);
	const settings = useStore(settingsStore);
	return (
		<Dialog
			open={section !== null}
			onOpenChange={(open) => {
				if (!open) closeSettingsWindow();
			}}
		>
			{/* Same shell as the desktop settings window: sidebar and content side
			    by side (`flex`, not the dialog's default `grid`, which stacked the
			    sidebar above the pane), and only the content column scrolls. */}
			<DialogContent
				data-tablet-settings
				className="flex h-[min(90dvh,48rem)] w-[96vw] max-w-5xl flex-row items-stretch gap-0 overflow-hidden p-0 sm:max-w-5xl"
				showCloseButton={false}
			>
				<DialogTitle className="sr-only">{t("tabs.settings")}</DialogTitle>
				<Suspense fallback={null}>
					<SettingsContent
						section={(section ?? "appearance") as SettingsSection}
						settings={settings}
						onChange={patchSettings}
						onSectionChange={(next) =>
							tabletSettings.setState({ section: next })
						}
						onClose={closeSettingsWindow}
					/>
				</Suspense>
			</DialogContent>
		</Dialog>
	);
}
