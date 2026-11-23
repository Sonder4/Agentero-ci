import { ThemeProvider, useTheme } from "next-themes";
import { type ReactNode, useEffect } from "react";
import { useSettings } from "@/hooks/use-app-stores";
import { applyNativeWindowTheme } from "@/lib/shell/native-window-theme";
import { watchNightMode } from "@/lib/ui/night-mode";

function SyncTheme() {
	const { setTheme } = useTheme();
	const preference = useSettings((s) => s.theme);
	const nightModeEnabled = useSettings((s) => s.nightModeEnabled);
	const nightModeStart = useSettings((s) => s.nightModeStart);
	const nightModeEnd = useSettings((s) => s.nightModeEnd);
	useEffect(
		() =>
			watchNightMode(
				{ nightModeEnabled, nightModeStart, nightModeEnd },
				(active) => {
					const effective = active ? "dark" : preference;
					setTheme(effective);
					applyNativeWindowTheme(effective);
				},
			),
		[nightModeEnabled, nightModeStart, nightModeEnd, preference, setTheme],
	);
	return null;
}

export function AppThemeProvider({ children }: { children: ReactNode }) {
	return (
		<ThemeProvider attribute="class" defaultTheme="system" enableSystem>
			<SyncTheme />
			{children}
		</ThemeProvider>
	);
}
