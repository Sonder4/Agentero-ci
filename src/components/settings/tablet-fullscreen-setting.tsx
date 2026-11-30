import { useTranslation } from "react-i18next";
import { SettingsRow } from "@/components/settings/settings-layout";
import {
	Select,
	SelectContent,
	SelectItem,
	SelectTrigger,
	SelectValue,
} from "@/components/ui/select";
import {
	setTabletFullscreenMode,
	TABLET_FULLSCREEN_MODES,
	type TabletFullscreenMode,
	useTabletFullscreenMode,
} from "@/lib/shell/tablet-fullscreen";

export function TabletFullscreenSetting() {
	const { t } = useTranslation("settings");
	const mode = useTabletFullscreenMode();
	const label = t("appearance.tabletFullscreen.label");
	return (
		<SettingsRow label={label}>
			<Select
				value={mode}
				onValueChange={(value) =>
					setTabletFullscreenMode(value as TabletFullscreenMode)
				}
			>
				<SelectTrigger
					aria-label={label}
					size="sm"
					data-ui-action="settings.appearance.tabletFullscreen"
				>
					<SelectValue />
				</SelectTrigger>
				<SelectContent>
					{TABLET_FULLSCREEN_MODES.map((value) => (
						<SelectItem
							key={value}
							value={value}
							data-ui-action={`settings.appearance.tabletFullscreen.${value}`}
						>
							{t(`appearance.tabletFullscreen.${value}`)}
						</SelectItem>
					))}
				</SelectContent>
			</Select>
		</SettingsRow>
	);
}
