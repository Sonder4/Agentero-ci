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

/** `dark` or `light`: the theme actually applied, not the user's preference. */
export function effectiveThemeValue(
	resolvedTheme: string | undefined,
): "dark" | "light" {
	return resolvedTheme === "dark" ? "dark" : "light";
}

/**
 * Read-only probe for scripts: `ui assert shell.theme.current --state
 * value=dark`. It reflects night mode and "follow system" because it reads
 * the resolved theme. Visually hidden, so `ui actions` may not list it.
 */
function ThemeStateProbe() {
	const { resolvedTheme } = useTheme();
	const value = effectiveThemeValue(resolvedTheme);
	return (
		<span
			data-ui-action="shell.theme.current"
			data-ui-value={value}
			className="sr-only"
		>
			{value}
		</span>
	);
}

export function AppThemeProvider({ children }: { children: ReactNode }) {
	return (
		<ThemeProvider attribute="class" defaultTheme="system" enableSystem>
			<SyncTheme />
			<ThemeStateProbe />
			{children}
		</ThemeProvider>
	);
}
