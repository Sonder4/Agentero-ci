/**
 * Sidebar toggle + Research / Writing switch. With a Vault open on Windows
 * and Linux this sits in the left rail's top row (Claude-desktop style); when
 * the rail is collapsed the same controls lead the Dock tab row instead.
 */

import { PanelLeft, SlidersHorizontal } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { Button } from "@/components/ui/button";
import {
	Tooltip,
	TooltipContent,
	TooltipProvider,
	TooltipTrigger,
} from "@/components/ui/tooltip";
import { WorkspaceModeSwitch } from "@/components/writing/workspace-mode-switch";
import { useUiStore } from "@/hooks/use-app-stores";
import { useShortcutLabel } from "@/hooks/use-shortcut-label";
import { isTabletWorkspace } from "@/lib/core/tauri";
import { cn } from "@/lib/core/utils";
import { openSettingsWindow } from "@/lib/shell/settings-window";
import { toggleSidebar } from "@/lib/shell/ui-store";
import { workspaceModeStore } from "@/lib/workspace/mode";
import { setWorkspaceMode } from "@/lib/workspace/mode-switch";

export function SidebarToggleButton({
	collapsed,
	onToggle,
}: {
	collapsed: boolean;
	onToggle: () => void;
}) {
	const { t } = useTranslation("app");
	const shortcut = useShortcutLabel("toggleSidebar");
	return (
		<Tooltip>
			<TooltipTrigger asChild>
				<Button
					variant="ghost"
					size="icon-sm"
					data-tb-sidebar
					data-ui-action="vault.sidebar.toggle"
					data-hint
					data-hint-priority="1"
					aria-label={
						collapsed
							? t("titlebar.showLeftSidebar")
							: t("titlebar.hideLeftSidebar")
					}
					aria-pressed={!collapsed}
					onClick={onToggle}
				>
					<PanelLeft className="size-3.5" />
				</Button>
			</TooltipTrigger>
			<TooltipContent side="bottom">
				{collapsed
					? t("titlebar.showSidebarHint", { shortcut })
					: t("titlebar.hideSidebarHint", { shortcut })}
			</TooltipContent>
		</Tooltip>
	);
}

/** `rail`: the left rail's top row. `dock`: leading Dock header controls. */
export function TabletSettingsButton({
	onOpen = openSettingsWindow,
}: {
	onOpen?: () => void;
}) {
	const { t } = useTranslation("app");
	const label = t("titlebar.settings");
	return (
		<Tooltip>
			<TooltipTrigger asChild>
				<Button
					type="button"
					variant="ghost"
					size="icon-sm"
					aria-label={label}
					data-ui-action="tablet.settings.open"
					onClick={() => onOpen()}
				>
					<SlidersHorizontal className="size-3.5" aria-hidden />
				</Button>
			</TooltipTrigger>
			<TooltipContent side="bottom">{label}</TooltipContent>
		</Tooltip>
	);
}

export function SidebarNavigation({
	variant,
	drawerOpen,
	onToggleDrawer,
}: {
	variant: "rail" | "dock";
	drawerOpen?: boolean;
	onToggleDrawer?: () => void;
}) {
	const collapsed = useUiStore((s) => s.sidebarCollapsed);
	const mode = useStore(workspaceModeStore, (s) => s.mode);
	const tablet = isTabletWorkspace();
	return (
		<TooltipProvider delayDuration={250}>
			<div
				data-sidebar-navigation={variant}
				className={cn(
					"flex shrink-0 items-center gap-1 select-none",
					variant === "rail" ? "h-9 px-2" : "h-full pr-1 pl-2",
				)}
			>
				<SidebarToggleButton
					collapsed={onToggleDrawer ? !drawerOpen : collapsed}
					onToggle={onToggleDrawer ?? toggleSidebar}
				/>
				{variant === "rail" ? (
					<div className="min-w-0 flex-1 self-stretch" data-tauri-drag-region />
				) : null}
				<WorkspaceModeSwitch value={mode} onChange={setWorkspaceMode} compact />
				{tablet && <TabletSettingsButton />}
			</div>
		</TooltipProvider>
	);
}
