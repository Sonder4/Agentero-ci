/**
 * Shared AI rail: ChatGPT web and the current Agent, retained across modes.
 * Subscribes to stores directly.
 */

import { Globe } from "lucide-react";
import { lazy, Suspense, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { AgentLogo } from "@/components/agent/agent-logo";
import { ChatGPTIcon } from "@/components/agent/open-in-chat";
import {
	useWindowCaptionInRail,
	WindowCaptionButtons,
	WindowCaptionInRailContext,
} from "@/components/shell/window-caption-buttons";
import { Button } from "@/components/ui/button";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import {
	useLibraryStore,
	useSettings,
	useUiStore,
	useVaultStore,
	useWorkspaceStore,
} from "@/hooks/use-app-stores";
import { isTabletWorkspace } from "@/lib/core/tauri";
import { cn } from "@/lib/core/utils";
import { settingsSectionOnThisDevice } from "@/lib/shell/settings-sections";
import { openSettingsWindow } from "@/lib/shell/settings-window";
import {
	setAgentPanelMounted,
	setChatGptPanelMounted,
	setRightSidebarTab,
} from "@/lib/shell/ui-store";
import {
	openRightTab,
	selectAiSidebarMode,
} from "@/lib/shell/ui-window-actions";
import { supportsSidebarBrowser } from "@/lib/web-view/sidebar-browser-url";
import { openCitation } from "@/lib/workspace/actions";

// The Agent panel is lazy-loaded: it isn't mounted until the agent sidebar is
// opened, so its (large) bundle stays out of the initial chunk.
const AgentPanel = lazy(() =>
	import("@/components/agent/agent-panel").then((m) => ({
		default: m.AgentPanel,
	})),
);
const ChatGptSidebarPanel = lazy(() =>
	import("@/components/chatgpt/chatgpt-sidebar-panel").then((m) => ({
		default: m.ChatGptSidebarPanel,
	})),
);

const SidebarBrowserPanel = lazy(() =>
	import("@/components/shell/sidebar-browser-panel").then((m) => ({
		default: m.SidebarBrowserPanel,
	})),
);

function onOpenAgentSettings(): void {
	openSettingsWindow("agent");
}

function handleAgentOpenSource(source: string): void {
	openCitation(source);
}

export function RightSidebar({
	forceOpen = false,
}: {
	forceOpen?: boolean;
} = {}) {
	const { t } = useTranslation(["app"]);
	const captionInRail = useWindowCaptionInRail();
	const rightSidebarOpen = useUiStore((s) => s.rightSidebarOpen) || forceOpen;
	const preferredTab = useUiStore((s) => s.rightSidebarTab);
	const tablet = isTabletWorkspace();
	const rightSidebarTab = tablet ? "agent" : preferredTab;
	const [browserMounted, setBrowserMounted] = useState(false);
	const agentPanelMounted = useUiStore((s) => s.agentPanelMounted);
	const chatgptPanelMounted = useUiStore((s) => s.chatgptPanelMounted);
	const featurePoppedOut = useUiStore((s) => s.featurePoppedOut);
	const vaultPath = useVaultStore((s) => s.vaultPath);
	const vaultMdFiles = useVaultStore((s) => s.vaultMdFiles);
	const vaultDirPaths = useVaultStore((s) => s.vaultDirPaths);
	const vaultPaperPaths = useVaultStore((s) => s.vaultPaperPaths);
	const paperMetaByRelPath = useLibraryStore((s) => s.paperMetaByRelPath);
	const paperTreeLabelMode = useSettings((s) => s.paperTreeLabelMode);
	const workspacePath = useWorkspaceStore(
		(s) => s.tabs.find((tab) => tab.id === s.activeTabId)?.path ?? null,
	);
	const workspaceTitle = useWorkspaceStore(
		(s) =>
			s.tabs.find((tab) => tab.id === s.activeTabId)?.paperMeta?.title ?? null,
	);
	const selectedPath = workspacePath;
	const selectedPaperTitle = workspaceTitle;

	// Annotations tab was removed; migrate any persisted "annotations" state to
	// "agent" so the right rail does not open empty.
	useEffect(() => {
		if (rightSidebarTab === "annotations") {
			setRightSidebarTab("agent");
		}
	}, [rightSidebarTab]);

	useEffect(() => {
		if (!rightSidebarOpen) return;
		if (rightSidebarTab === "chatgpt") setChatGptPanelMounted(true);
		else if (rightSidebarTab === "browser") setBrowserMounted(true);
		else setAgentPanelMounted(true);
	}, [rightSidebarOpen, rightSidebarTab]);

	// Singleton feature windows own the surface — do not also host in the rail.
	const agentInWindow = Boolean(featurePoppedOut.agent);

	return (
		<Tabs
			data-tablet-bottom-safe
			value={rightSidebarTab === "annotations" ? "agent" : rightSidebarTab}
			onValueChange={(mode) => {
				if (mode === "browser") setRightSidebarTab("browser");
				else selectAiSidebarMode(mode === "chatgpt" ? "chat" : "codex");
			}}
			className={cn("h-full min-h-0 gap-0", !rightSidebarOpen && "hidden")}
		>
			{!tablet && (
				<div
					className={cn(
						"flex h-10 shrink-0 items-center border-b pl-2",
						!captionInRail && "pr-2",
					)}
				>
					<TabsList aria-label={t("labels.aiMode")} className="h-7!">
						<TabsTrigger
							value="chatgpt"
							data-ui-action="ai.sidebar.mode.chat"
							className="gap-1.5 px-2 text-xs motion-reduce:transition-none"
						>
							<ChatGPTIcon className="size-3.5" />
							Chat
						</TabsTrigger>
						<TabsTrigger
							value="agent"
							data-ui-action="ai.sidebar.mode.codex"
							className="gap-1.5 px-2 text-xs motion-reduce:transition-none"
						>
							<AgentLogo template="codex-acp" className="size-3.5" plain />
							Codex
						</TabsTrigger>
						{supportsSidebarBrowser() && (
							<TabsTrigger
								value="browser"
								data-ui-action="browser.open"
								aria-label={t("sidebarBrowser.title")}
								className="px-2"
							>
								<Globe className="size-3.5" aria-hidden />
							</TabsTrigger>
						)}
					</TabsList>
					<div
						className="min-w-0 flex-1 self-stretch"
						data-tauri-drag-region={captionInRail ? "" : undefined}
					/>
					{captionInRail && <WindowCaptionButtons className="[&>button]:w-8" />}
				</div>
			)}
			{/* Keep AgentPanel alive when switching rail tabs, but never while
			    the agent singleton window is open. */}
			{!agentInWindow &&
				(agentPanelMounted ||
					(rightSidebarOpen && rightSidebarTab === "agent")) && (
					<TabsContent
						value="agent"
						forceMount
						className={cn(
							"min-h-0 overflow-hidden",
							(!rightSidebarOpen || rightSidebarTab !== "agent") && "hidden",
						)}
					>
						<Suspense fallback={null}>
							<WindowCaptionInRailContext.Provider value={false}>
								<AgentPanel
									vaultPath={vaultPath}
									selectedPath={selectedPath}
									selectedPaperTitle={selectedPaperTitle}
									vaultMarkdownPaths={vaultMdFiles}
									vaultDirectoryPaths={vaultDirPaths}
									vaultPaperPaths={vaultPaperPaths}
									paperMetaByRelPath={paperMetaByRelPath}
									paperTreeLabelMode={paperTreeLabelMode}
									className="min-h-0 h-full"
									title={t("labels.agent")}
									autoFocus={rightSidebarOpen && rightSidebarTab === "agent"}
									onOpenAgentSettings={
										settingsSectionOnThisDevice("agent")
											? onOpenAgentSettings
											: undefined
									}
									onOpenSource={handleAgentOpenSource}
								/>
							</WindowCaptionInRailContext.Provider>
						</Suspense>
					</TabsContent>
				)}
			{agentInWindow && rightSidebarTab === "agent" && (
				<TabsContent value="agent" className="flex items-center justify-center">
					<Button
						variant="ghost"
						data-ui-action="ai.sidebar.codex.focusWindow"
						onClick={() => openRightTab("agent")}
					>
						{t("windows.titleAgent")}
					</Button>
				</TabsContent>
			)}
			{chatgptPanelMounted && (
				<TabsContent
					value="chatgpt"
					forceMount
					className={cn(
						"min-h-0 overflow-hidden",
						(!rightSidebarOpen || rightSidebarTab !== "chatgpt") && "hidden",
					)}
				>
					<Suspense fallback={null}>
						<ChatGptSidebarPanel
							active={rightSidebarOpen && rightSidebarTab === "chatgpt"}
						/>
					</Suspense>
				</TabsContent>
			)}
			{browserMounted && (
				<TabsContent
					value="browser"
					forceMount
					className={cn(
						"min-h-0 overflow-hidden",
						(!rightSidebarOpen || rightSidebarTab !== "browser") && "hidden",
					)}
				>
					<Suspense fallback={null}>
						<SidebarBrowserPanel
							visible={rightSidebarOpen && rightSidebarTab === "browser"}
						/>
					</Suspense>
				</TabsContent>
			)}
		</Tabs>
	);
}
