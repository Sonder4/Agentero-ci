/**
 * App shell: thin composition layer. Domain state lives in zustand vanilla
 * stores (`src/lib/<domain>/store.ts`) and behavior in plain action modules;
 * heavy surfaces (file tree, dockview workspace, right rail, dialogs)
 * subscribe to their own slices so the shell re-renders only on layout-level
 * changes (vault switch, rail collapse, PDF immersive mode).
 */

import { FolderOpen, MessageCircle, Minimize2 } from "lucide-react";
import {
	Fragment,
	useCallback,
	useEffect,
	useRef,
	useState,
	useSyncExternalStore,
} from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { OnboardingRoot } from "@/components/onboarding/onboarding-root";
import { TabletSettings } from "@/components/settings/tablet-settings";
import { AppDialogs } from "@/components/shell/app-dialogs";
import { BackgroundTasksPanel } from "@/components/shell/background-tasks-panel";
import { ErrorBoundary } from "@/components/shell/error-boundary";
import { fileTreeHandle } from "@/components/shell/file-tree-registry";
import { HintModeProvider } from "@/components/shell/hint-mode-provider";
import { RightSidebar } from "@/components/shell/right-sidebar";
import { SidebarNavigation } from "@/components/shell/sidebar-navigation";
import { TabletVaultConnection } from "@/components/shell/tablet-vault-connection";
import { TitleBar } from "@/components/shell/title-bar";
import { VaultSidebar } from "@/components/shell/vault-sidebar";
import { VaultWelcome } from "@/components/shell/vault-welcome";
import { WikiNavProvider } from "@/components/shell/wiki-nav-provider";
import {
	hasWindowCaption,
	useTopEdgeWindowDrag,
	WindowCaptionInRailContext,
} from "@/components/shell/window-caption-buttons";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog";
import {
	ResizableGroup,
	ResizableHandle,
	ResizablePanel,
} from "@/components/ui/resizable";
import { resolveActivePdfHandle } from "@/components/viewer";
import { WorkspaceHost } from "@/components/workspace/workspace-host";
import { WritingDialogs } from "@/components/writing/writing-dialogs";
import { useAndroidTabletWindow } from "@/hooks/use-android-tablet-window";
import { useAppBootstrap } from "@/hooks/use-app-bootstrap";
import { useAppShortcuts } from "@/hooks/use-app-shortcuts";
import {
	useUiStore,
	useVaultStore,
	useWorkspaceStore,
} from "@/hooks/use-app-stores";
import { useAutoHideChrome } from "@/hooks/use-auto-hide-chrome";
import { useBridgeVaultFollow } from "@/hooks/use-bridge-vault-follow";
import { useConfigReminders } from "@/hooks/use-config-reminders";
import { useConnectorSync } from "@/hooks/use-connector-sync";
import { useExternalFileDrop } from "@/hooks/use-external-file-drop";
import { useFeatureTour } from "@/hooks/use-feature-tour";
import { useFlushMarkdownOnClose } from "@/hooks/use-flush-markdown-on-close";
import { useLayoutModelPrefetch } from "@/hooks/use-layout-model-prefetch";
import { useMcpSync } from "@/hooks/use-mcp-sync";
import { useNativeMenuEvents } from "@/hooks/use-native-menu-events";
import { useAnyModalOverlayOpen } from "@/hooks/use-overlay-registration";
import { usePaperBackfillPrompt } from "@/hooks/use-paper-backfill-prompt";
import {
	RAIL_COLLAPSED_MAX_PX,
	RIGHT_SIDEBAR_MAX_RATIO,
	RIGHT_SIDEBAR_MIN_PX,
	SIDEBAR_MIN_PX,
	useLeftRailMaxSize,
	useShellLayout,
} from "@/hooks/use-shell-layout";
import { useVaultFileEvents } from "@/hooks/use-vault-file-events";
import {
	agentChromeStore,
	getAgentChromeState,
} from "@/lib/agent/agent-chrome-store";
import { listAgents } from "@/lib/agent/api";
import { presentAgentComposer } from "@/lib/agent/composer-focus";
import {
	listenOpenAgentWithPrompt,
	setPendingAgentComposerPrompt,
} from "@/lib/agent/composer-seed";
import { prefetchAgentCatalog } from "@/lib/agent/prefetch-catalog";
import {
	runSelectionAddToChat,
	runSelectionQuickChat,
} from "@/lib/agent/selection-quick-chat";
import { pinActiveSelection } from "@/lib/agent/selection-store";
import { addChatGptQuote } from "@/lib/chatgpt/store";
import {
	listenChatGptOpenInMain,
	openChatGptSidebar,
} from "@/lib/chatgpt/window";
import { closeTopOverlay } from "@/lib/core/overlay-stack";
import { isMacOS, isTabletWorkspace, isTauri } from "@/lib/core/tauri";
import { cn } from "@/lib/core/utils";
import { doctorSetDirtyPaths } from "@/lib/doctor/api";
import {
	isCommittedRefreshPath,
	noteExternalLibraryPaths,
	noteTreePaths,
} from "@/lib/lifecycle/refresh-wave";
import { openMagicWand } from "@/lib/paper/import-actions";
import { UI_SCALE_PRESETS } from "@/lib/settings";
import { cycleAgentPermissionMode } from "@/lib/settings/agent-permission";
import { getSettings, patchSettings } from "@/lib/settings/react-store";
import { fullscreenButtonDisabled } from "@/lib/shell/fullscreen-entry";
import {
	commitShellRailWidths,
	RAIL_RECORD_MIN_PX,
} from "@/lib/shell/layout-persist";
import {
	createPanelGroupIdSource,
	isPanelLayoutMismatchError,
	workspacePanelIds,
} from "@/lib/shell/panel-group-id";
import {
	openSettingsWindow,
	toggleSettingsWindow,
} from "@/lib/shell/settings-window";
import {
	dismissTabletFloatingSurface,
	handleTabletBack,
	isTabletSurfaceEscape,
	TABLET_BACK_EVENT,
} from "@/lib/shell/tablet-back";
import {
	tabletFullscreenActive,
	useTabletFullscreenMode,
} from "@/lib/shell/tablet-fullscreen";
import {
	type LayoutMode,
	layout,
	openPalette,
	setLayoutMode,
	setRightSidebarOpenState,
	setSidebarCollapsedState,
	toggleSidebar,
	uiStore,
} from "@/lib/shell/ui-store";
import {
	openRightTab,
	toggleAiSidebarMode,
	toggleChat,
} from "@/lib/shell/ui-window-actions";
import { toggleBorderlessFullscreen } from "@/lib/shell/window-fullscreen";
import {
	createNewVault,
	deleteSelectedPath,
	migrateZoteroFromWelcome,
	newWindow,
	openRecentVault,
	openRemoteVault,
	openSelectedInTerminal,
	openVault,
	refreshAll,
	removeRecent,
	revealSelectedInFinder,
} from "@/lib/vault/actions";
import { isRemoteVaultHandle } from "@/lib/vault/remote/remote-vault";
import { vaultStore } from "@/lib/vault/store";
import { renameMayAffectWikiTargets } from "@/lib/wiki";
import { handleExternalRename } from "@/lib/wiki/actions";
import {
	scheduleWikiRebuild,
	shouldIgnoreInternalRenameEvent,
} from "@/lib/wiki/store";
import {
	applyDiskChange,
	closeTabOrWindow,
	cycleActiveGroupTab,
	cycleActiveTab,
	dirtyVaultPaths,
	reopenClosedTab,
	selectLibrary,
	splitActivePane,
} from "@/lib/workspace/actions";
import { toggleActiveMarkdownSource } from "@/lib/workspace/markdown-source-toggle";
import { workspaceModeStore } from "@/lib/workspace/mode";
import { setWorkspaceMode } from "@/lib/workspace/mode-switch";
import { getActiveTab, workspaceStore } from "@/lib/workspace/store";
import { isPdfPath } from "@/lib/workspace/viewer";
import { subscribePdfHandles } from "@/lib/workspace/viewer/pdf-viewer-registry";
import { toggleWritingSource } from "@/lib/writing/source-panel";

// macOS keeps native traffic lights (Overlay title bar) and a native menu bar.
// Other desktop platforms also use native decorations, but have no native menu
// bar, so the title bar shows a Settings gear as the entry point.
const isMacDesktop = isTauri() && isMacOS();
const tabletWorkspace = isTabletWorkspace();
const showSettingsGear = isTauri() && !isMacOS() && !tabletWorkspace;

function tabletDrawerMedia() {
	return window.matchMedia("(orientation: portrait), (max-width: 959px)");
}

function subscribeTabletDrawer(onChange: () => void) {
	if (!tabletWorkspace) return () => {};
	const media = tabletDrawerMedia();
	media.addEventListener("change", onChange);
	return () => media.removeEventListener("change", onChange);
}

function useTabletDrawers() {
	return useSyncExternalStore(
		subscribeTabletDrawer,
		() => tabletWorkspace && tabletDrawerMedia().matches,
	);
}

function zoomIn(): void {
	const current = getSettings().uiScale;
	const idx = UI_SCALE_PRESETS.findIndex((s) => s > current);
	const next = idx === -1 ? current : UI_SCALE_PRESETS[idx];
	if (next !== current) patchSettings({ uiScale: next });
}

function zoomOut(): void {
	const current = getSettings().uiScale;
	let next = current;
	for (let i = UI_SCALE_PRESETS.length - 1; i >= 0; i--) {
		if (UI_SCALE_PRESETS[i] < current) {
			next = UI_SCALE_PRESETS[i];
			break;
		}
	}
	if (next !== current) patchSettings({ uiScale: next });
}

function zoomReset(): void {
	if (getSettings().uiScale !== 1) patchSettings({ uiScale: 1 });
}

function toggleImmersiveReading(): void {
	// PDF tabs and writing project panels can read fullscreen.
	if (
		!uiStore.getState().immersiveReading &&
		!resolveActivePdfHandle() &&
		!getActiveTab()?.writingRoot
	)
		return;
	layout()?.toggleImmersiveReading();
}

/**
 * Frameless Windows shell: caption buttons sit at the far right of the top
 * row. With the title merged into the Dock row, an open Agent rail owns
 * that corner; otherwise the top-right Dock group does.
 */
/**
 * Windows / Linux with a Vault and an open tab: no separate title row. The
 * left rail's top row holds the sidebar toggle and mode switch, and the Dock
 * tab row carries the remaining window controls (Claude-desktop style). macOS
 * keeps its traffic-light title row.
 */
function useUnifiedChrome(): boolean {
	const hasVault = useVaultStore((s) => s.vaultPath !== null);
	const hasTabs = useWorkspaceStore(({ tabs }) => tabs.length > 0);
	return !isMacDesktop && hasVault && hasTabs;
}

function useCaptionInRail(): boolean {
	const unifiedChrome = useUnifiedChrome();
	const agentRailOnTop = useUiStore(
		(s) => !s.immersiveReading && s.rightSidebarOpen,
	);
	return hasWindowCaption && unifiedChrome && agentRailOnTop;
}

/** Title bar wrapper: subscribes to tabs/ui itself so the shell stays still. */
function AppTitleBar({
	embedded = false,
	drawer,
	onDrawer,
}: {
	embedded?: boolean;
	drawer?: "vault" | "agent" | null;
	onDrawer?: (side: "vault" | "agent") => void;
}) {
	const captionInRail = useCaptionInRail();
	const sidebarCollapsed = useUiStore((s) => s.sidebarCollapsed);
	const rightSidebarOpen = useUiStore((s) => s.rightSidebarOpen);
	const layoutMode = useUiStore((s) => s.layoutMode);
	const workspaceMode = useStore(workspaceModeStore, (s) => s.mode);
	const hasVault = useVaultStore((s) => s.vaultPath !== null);
	// Papers and writing projects share the same fullscreen entry.
	// Paper tabs point at the paper folder and show its PDF (`mode: "pdf"`), so
	// the path alone misses them; the tablet then had no visible entry.
	const fullscreenTarget = useWorkspaceStore(({ tabs, activeTabId }) => {
		const tab = tabs.find((t) => t.id === activeTabId);
		if (!tab) return null;
		if (tab.writingRoot) return "writing";
		return tab.mode === "pdf" || isPdfPath(tab.path) ? "pdf" : null;
	});
	const showFullscreen = fullscreenTarget !== null;
	// On the tablet a paper reads fullscreen through its PDF viewer: until that
	// viewer has registered, the button would do nothing, so keep it visible
	// but disabled there (see fullscreenButtonDisabled).
	// The snapshot is re-read on every render; subscribing to the active tab id
	// makes a switch between two papers re-render too.
	useWorkspaceStore(({ activeTabId }) => activeTabId);
	const pdfReady = useSyncExternalStore(
		subscribePdfHandles,
		() => resolveActivePdfHandle() !== null,
		() => false,
	);
	const fullscreenDisabled = fullscreenButtonDisabled(
		fullscreenTarget,
		pdfReady,
		tabletWorkspace,
	);
	// PERF: stable identity — an inline arrow would break TitleBar's memo.
	const applyLayoutMode = useCallback(
		(mode: Exclude<LayoutMode, "custom">) => layout()?.applyLayoutMode(mode),
		[],
	);

	return (
		<TitleBar
			isMacDesktop={isMacDesktop}
			showSettingsGear={showSettingsGear}
			showSidebarToggle={!tabletWorkspace || hasVault}
			sidebarCollapsed={onDrawer ? drawer !== "vault" : sidebarCollapsed}
			rightSidebarOpen={onDrawer ? drawer === "agent" : rightSidebarOpen}
			layoutMode={layoutMode}
			embedded={embedded}
			workspaceMode={hasVault ? workspaceMode : undefined}
			onChangeWorkspaceMode={setWorkspaceMode}
			showFullscreen={showFullscreen}
			fullscreenDisabled={fullscreenDisabled}
			showWindowCaption={hasWindowCaption && !captionInRail}
			onToggleSidebar={onDrawer ? () => onDrawer("vault") : toggleSidebar}
			onToggleAgent={onDrawer ? () => onDrawer("agent") : toggleChat}
			onApplyLayoutMode={applyLayoutMode}
			onToggleImmersive={toggleImmersiveReading}
			onOpenSettings={openSettingsWindow}
		/>
	);
}

/** Welcome / no-vault center pane (desktop picker or web hint). */
function WelcomeCenter() {
	const { t } = useTranslation(["app"]);
	const busy = useVaultStore((s) => s.busy);
	const recentVaults = useVaultStore((s) => s.recentVaults);
	if (!isTauri()) {
		return (
			<div className="agentero-scroll flex min-h-0 flex-1 select-none flex-col items-center justify-center gap-4 bg-muted/30 p-6 text-center">
				<FolderOpen className="size-10 text-muted-foreground" />
				<div className="max-w-xs space-y-2">
					<p className="font-medium text-sm">{t("vault.noVaultOpenTitle")}</p>
					<p className="text-muted-foreground text-xs">
						{t("vault.runTauriPrefix")}{" "}
						<code className="select-text rounded bg-muted px-1 py-0.5">
							pnpm tauri dev
						</code>{" "}
						{t("vault.runTauriSuffix")}
					</p>
				</div>
			</div>
		);
	}
	return (
		<VaultWelcome
			recentVaults={recentVaults}
			busy={busy}
			onOpenVault={() => void openVault()}
			onOpenRemoteVault={(args) => void openRemoteVault(args)}
			onCreateVault={() => void createNewVault()}
			onMigrateZotero={() => void migrateZoteroFromWelcome()}
			onOpenRecent={(path) => void openRecentVault(path)}
			onRemoveRecent={removeRecent}
		/>
	);
}

export default function App() {
	const { t } = useTranslation(["app", "agent"]);
	useAppBootstrap();
	useConnectorSync();
	useMcpSync();
	// Mobile access follows the Vault this main window opens.
	useBridgeVaultFollow();
	useLayoutModelPrefetch();
	// Cancel WebView navigation and route unclaimed external PDF drops globally.
	useExternalFileDrop();
	// First-vault highlight tour (driver.js) + Settings replay listener.
	useFeatureTour();
	// Low-frequency config reminders (#658): startup layout-model hint.
	useConfigReminders();
	// Vault backfill prompt: lib decides when, this window renders the toast.
	usePaperBackfillPrompt();
	const vaultPath = useVaultStore((s) => s.vaultPath);
	const unifiedChrome = useUnifiedChrome();
	const useDrawers = useTabletDrawers();
	// The workspace group gains / loses rail panels (Vault open, tablet drawer
	// breakpoint). A fresh group id per panel set keeps the panel library from
	// pairing one set's cached layout with another set's panels.
	const [workspaceGroupIdFor] = useState(() =>
		createPanelGroupIdSource("workspace"),
	);
	const workspaceGroupId = workspaceGroupIdFor(
		workspacePanelIds({ hasVault: Boolean(vaultPath), drawers: useDrawers }),
	);
	const [drawer, setDrawer] = useState<"vault" | "agent" | null>(null);
	const toggleDrawer = (side: "vault" | "agent") => {
		if (side === "vault" && !vaultPath) return;
		setDrawer((current) => (current === side ? null : side));
	};
	const captionInRail = useCaptionInRail();
	useTopEdgeWindowDrag(hasWindowCaption);
	const {
		sidebarPanelRef,
		rightSidebarPanelRef,
		sourcePanelRef,
		sidebarAsideRef,
		editorPaneRef,
		leftWidthPxRef,
		rightWidthPxRef,
		initialLeftPx,
		initialRightPx,
	} = useShellLayout(vaultPath);
	const leftRailMaxSize = useLeftRailMaxSize();

	const sidebarCollapsed = useUiStore((s) => s.sidebarCollapsed);
	const rightSidebarOpen = useUiStore((s) => s.rightSidebarOpen);
	const immersiveReading = useUiStore((s) => s.immersiveReading);
	const activePdf = useWorkspaceStore(({ tabs, activeTabId }) =>
		tabs.some((tab) => tab.id === activeTabId && tab.mode === "pdf"),
	);
	const fullscreenMode = useTabletFullscreenMode();
	// Immersive reading always hides the system bars; otherwise the user's
	// tablet fullscreen setting decides (always / while reading / off).
	useAndroidTabletWindow(
		immersiveReading || tabletFullscreenActive(fullscreenMode, activePdf),
	);

	useEffect(() => {
		if (!tabletWorkspace) return;
		const onBack = (event: Event) => {
			const handled = handleTabletBack({
				dismissOverlay: () =>
					dismissTabletFloatingSurface() || closeTopOverlay(),
				closeRail: () => {
					if (useDrawers) {
						if (drawer === null) return false;
						setDrawer(null);
						return true;
					}
					const controller = layout();
					if (!controller) return false;
					const state = uiStore.getState();
					if (state.rightSidebarOpen) {
						controller.setRightCollapsed(true);
						return true;
					}
					if (vaultPath && !state.immersiveReading && !state.sidebarCollapsed) {
						controller.setLeftCollapsed(true);
						return true;
					}
					return false;
				},
				exitImmersive: () => {
					if (!uiStore.getState().immersiveReading) return false;
					toggleImmersiveReading();
					return true;
				},
				goToParent: () => {
					const tab = getActiveTab();
					if (!vaultPath || !tab || tab.kind === "library") return false;
					// Focus the library without closing document tabs or their drafts.
					selectLibrary();
					return true;
				},
			});
			if (handled) event.preventDefault();
		};
		window.addEventListener(TABLET_BACK_EVENT, onBack);
		return () => window.removeEventListener(TABLET_BACK_EVENT, onBack);
	}, [drawer, useDrawers, vaultPath]);
	const fullscreenControlsVisible = useAutoHideChrome(
		immersiveReading,
		editorPaneRef,
		"[data-fullscreen-agent]",
	);
	const isResizingRightRef = useRef(false);

	// Discover installed agents before reading the default for the chrome icon.
	// The Agent panel owns the icon once it has published its selection.
	useEffect(() => {
		if (!isTauri() || tabletWorkspace) return;
		let cancelled = false;
		void (async () => {
			await prefetchAgentCatalog();
			if (cancelled || getAgentChromeState().agentId) return;
			const res = await listAgents();
			if (cancelled || getAgentChromeState().agentId || !res.defaultId) return;
			const agent = res.agents.find((a) => a.id === res.defaultId);
			if (agent) {
				agentChromeStore.setState({
					agentId: agent.id,
					name: agent.name,
					template: agent.template,
				});
			}
		})();
		return () => {
			cancelled = true;
		};
	}, []);

	// The Settings window is a separate WebView. Mirror unsaved Markdown paths
	// into Host state so Doctor can reject a batch before touching any file.
	useEffect(() => {
		if (!isTauri() || tabletWorkspace) return;
		let lastPayload = "";
		const sync = () => {
			const root = vaultStore.getState().vaultPath;
			if (!root || isRemoteVaultHandle(root)) return;
			const paths = dirtyVaultPaths(root).sort();
			const payload = JSON.stringify([root, paths]);
			if (payload === lastPayload) return;
			lastPayload = payload;
			void doctorSetDirtyPaths(root, paths).catch((error) => {
				console.warn("[doctor] dirty-path sync failed", error);
			});
		};
		sync();
		const unsubscribeWorkspace = workspaceStore.subscribe(sync);
		const unsubscribeVault = vaultStore.subscribe(sync);
		return () => {
			unsubscribeWorkspace();
			unsubscribeVault();
		};
	}, []);

	// Settings Doctor → main: open Agent rail with a prefilled composer prompt.
	useEffect(() => {
		if (!isTauri()) return;
		let cancelled = false;
		let unlisten: (() => void) | undefined;
		void listenOpenAgentWithPrompt((payload) => {
			const text = payload.text.trim();
			if (!text) return;
			setPendingAgentComposerPrompt(text);
			openRightTab("agent");
			void (async () => {
				try {
					const { getCurrentWindow } = await import("@tauri-apps/api/window");
					await getCurrentWindow().setFocus();
				} catch {
					// ignore
				}
			})();
		}).then((off) => {
			if (cancelled) off();
			else unlisten = off;
		});
		return () => {
			cancelled = true;
			unlisten?.();
		};
	}, []);

	// Document and feature windows hand ChatGPT selection actions back to the
	// main window because only this window owns the native right-rail surface.
	useEffect(() => {
		if (!isTauri()) return;
		let cancelled = false;
		let unlisten: (() => void) | undefined;
		void listenChatGptOpenInMain(({ prompt, quote, site }) => {
			if (quote) addChatGptQuote(quote);
			void openChatGptSidebar(prompt ?? undefined, site);
		}).then((off) => {
			if (cancelled) off();
			else unlisten = off;
		});
		return () => {
			cancelled = true;
			unlisten?.();
		};
	}, []);

	// Host Vault filesystem watcher → editor reseed, tree refresh, wiki rebuild.
	useVaultFileEvents({
		vaultPath,
		onDiskChange: (absPath) => void applyDiskChange(absPath),
		onStructuralChange: (paths) => {
			noteTreePaths(paths.filter((path) => !isCommittedRefreshPath(path)));
		},
		onLibraryChange: noteExternalLibraryPaths,
		onWikiChange: scheduleWikiRebuild,
		shouldIgnoreEvent: shouldIgnoreInternalRenameEvent,
		onExternalRename: (rename, payload) => {
			if (renameMayAffectWikiTargets(payload.paths)) {
				void handleExternalRename(rename);
			}
		},
		onUnverifiedRename: (payload) => {
			// Incomplete OS rename pairs cannot authorize link rewrites. Path-extension
			// heuristics still run (md/pdf/images/dirs), but toasting every echo was
			// noisy for ordinary saves — log only.
			if (renameMayAffectWikiTargets(payload.paths)) {
				console.warn(
					"[wiki] unverified external rename; links left unchanged",
					payload.paths,
				);
			}
		},
	});

	const anyModalOverlayOpen = useAnyModalOverlayOpen();
	useFlushMarkdownOnClose();
	useAppShortcuts(anyModalOverlayOpen, {
		settings: toggleSettingsWindow,
		// Esc → dismiss top overlay (settings, palette, dialogs…)
		closeSheet: () => {
			closeTopOverlay();
		},
		newWindow: () => void newWindow(),
		openVault: () => void openVault(),
		createVault: () => void createNewVault(),
		refreshTree: refreshAll,
		revealInFinder: () => {
			if (!tabletWorkspace && !fileTreeHandle()?.isDriveSelectionActive())
				revealSelectedInFinder();
		},
		openInTerminal: () => {
			if (!tabletWorkspace && !fileTreeHandle()?.isDriveSelectionActive())
				openSelectedInTerminal();
		},
		deleteTreeItem: () => {
			if (!fileTreeHandle()?.isDriveSelectionActive()) deleteSelectedPath();
		},
		collapseTreeCurrent: () => {
			fileTreeHandle()?.collapseSelected();
		},
		collapseTreeDefault: () => {
			fileTreeHandle()?.collapseToDefault();
		},
		cutTreeItem: () => {
			const tree = fileTreeHandle();
			if (!tree?.isDriveSelectionActive()) tree?.cutSelected();
		},
		pasteTreeItem: () => {
			const tree = fileTreeHandle();
			if (!tree?.isDriveSelectionActive()) tree?.pasteIntoSelected();
		},
		magicWand: openMagicWand,
		quickOpen: () => openPalette("go"),
		commandPalette: () => openPalette("commands"),
		toggleMarkdownSource: () => toggleActiveMarkdownSource(),
		"writing.source.toggle": toggleWritingSource,
		toggleSidebar,
		toggleChat,
		cycleAgentPermission: cycleAgentPermissionMode,
		"ai.sidebar.mode.toggle": toggleAiSidebarMode,
		// ⌘K: in-page Quick chat (Ask) from the armed PDF / Plaza selection.
		quickChat: () => {
			runSelectionQuickChat();
		},
		// Pin a staged selection, surface the owning chat, and focus its composer.
		addSelectionToChat: () => {
			if (runSelectionAddToChat()) return;
			pinActiveSelection();
			presentAgentComposer();
		},
		focusSidebar: () => layout()?.focusSidebar(),
		focusEditor: () => layout()?.focusEditorPane(),
		focusNotes: () => layout()?.focusNotesEditor(),
		closeTab: () => {
			closeTabOrWindow();
		},
		reopenTab: reopenClosedTab,
		splitPane: splitActivePane,
		nextTab: () => cycleActiveTab(1),
		prevTab: () => cycleActiveTab(-1),
		nextGroupTab: () => cycleActiveGroupTab(1),
		prevGroupTab: () => cycleActiveGroupTab(-1),
		zoomIn,
		zoomOut,
		zoomReset,
		// ⌘. — toggle layout element selection for the paper being read.
		// Handles live on the PDF body tab; when NOTES is focused (default
		// split), resolve the sibling paper tab instead of requiring mode=pdf.
		layoutElementSelection: () => {
			resolveActivePdfHandle()?.toggleElementSelection();
		},
		// ⌥A — toggle full-text (layout) translation for the paper being read.
		// Same dual-pane-aware path as the toolbar Languages button.
		layoutTranslate: () => {
			resolveActivePdfHandle()?.toggleLayoutTranslate();
		},
		// F11 — Windows borderless fullscreen. Chrome stays. If immersive
		// reading is up, leave that instead of stacking a second fullscreen.
		toggleFullscreen: () => {
			if (uiStore.getState().immersiveReading) {
				toggleImmersiveReading();
				return;
			}
			void toggleBorderlessFullscreen();
		},
		immersiveReading: toggleImmersiveReading,
	});

	useEffect(() => {
		const onKey = (event: KeyboardEvent) => {
			if (event.key !== "Escape" || event.repeat || event.isComposing) return;
			if (isTabletSurfaceEscape(event)) return;
			if (!uiStore.getState().immersiveReading) return;
			if (event.defaultPrevented) return;
			const target = event.target;
			if (
				target instanceof Element &&
				target.closest("textarea, [contenteditable='true'], [role='dialog']")
			) {
				return;
			}
			event.preventDefault();
			toggleImmersiveReading();
		};
		window.addEventListener("keydown", onKey);
		return () => window.removeEventListener("keydown", onKey);
	}, []);

	useNativeMenuEvents({
		onSettings: openSettingsWindow,
		onOpenVault: () => void openVault(),
		onCreateVault: () => void createNewVault(),
		onRefresh: refreshAll,
		onToggleSidebar: toggleSidebar,
		onSplitPane: splitActivePane,
		onToggleChat: toggleChat,
		onCloseTabOrWindow: closeTabOrWindow,
	});

	// Persist a completed user resize into the active layout's width slot.
	// Ratios are stored as fractions of the window width — the same base
	// the restore path (railPxFromRatio) uses — so measured panel px map
	// 1:1 onto the saved values. Sub-threshold px (rails dragged shut)
	// keep the previously remembered width.
	const commitUserRailPx = (leftPx?: number, rightPx?: number) => {
		if (uiStore.getState().immersiveReading) return;
		const ratio = (px?: number) =>
			px !== undefined && px >= RAIL_RECORD_MIN_PX
				? px / window.innerWidth
				: undefined;
		commitShellRailWidths(
			{ leftRatio: ratio(leftPx), rightRatio: ratio(rightPx) },
			uiStore.getState().lastAppliedPreset ?? "custom",
			window.innerWidth,
		);
	};
	// Double-click resets the adjacent rail to its session default via an
	// imperative resize (isUserInteraction stays false), so persist the
	// known reset target directly instead of racing a DOM read-back.
	const commitRailReset = (side: "left" | "right") => {
		if (side === "right" && uiStore.getState().layoutMode !== "reading") {
			setLayoutMode("custom");
		}
		commitUserRailPx(
			side === "left" ? initialLeftPx : undefined,
			side === "right" ? initialRightPx : undefined,
		);
	};

	return (
		<HintModeProvider>
			<WikiNavProvider>
				<div
					data-tablet-workspace={tabletWorkspace ? "" : undefined}
					className="flex h-dvh max-h-dvh flex-col overflow-hidden bg-background text-foreground"
				>
					{/*
				  macOS title bar (traffic lights row): Tauri Overlay + hiddenTitle.
				  Height must match trafficLightPosition math in tao (≈32px → h-8).
				*/}
					{!immersiveReading && !unifiedChrome && (
						<AppTitleBar
							drawer={drawer}
							onDrawer={useDrawers ? toggleDrawer : undefined}
						/>
					)}

					<ErrorBoundary
						label="workspace"
						autoRecover={isPanelLayoutMismatchError}
					>
						<ResizableGroup
							id={workspaceGroupId}
							orientation="horizontal"
							className="h-full min-h-0 flex-1 overflow-hidden"
							onLayoutChanged={(_nextLayout, meta) => {
								// Only genuine user resizes (drag release / keyboard) update
								// the remembered widths; mount echoes, window resizes and
								// programmatic preset applies are filtered out here.
								if (!meta.isUserInteraction) return;
								// Only user resize of the right (Agent) rail transitions the
								// layout into custom. The left Vault sidebar is independent of
								// Agent / Notes presets.
								if (
									isResizingRightRef.current &&
									!uiStore.getState().immersiveReading &&
									uiStore.getState().layoutMode !== "reading"
								) {
									setLayoutMode("custom");
								}
								isResizingRightRef.current = false;
								commitUserRailPx(
									vaultPath
										? sidebarPanelRef.current?.getSize().inPixels
										: undefined,
									rightSidebarPanelRef.current?.getSize().inPixels,
								);
							}}
						>
							{vaultPath && !useDrawers ? (
								<Fragment>
									<ResizablePanel
										id="sidebar"
										panelRef={sidebarPanelRef}
										defaultSize={sidebarCollapsed ? 0 : initialLeftPx}
										minSize={SIDEBAR_MIN_PX}
										maxSize={leftRailMaxSize}
										collapsible
										collapsedSize={0}
										// Keep pixel width when the right rail or Notes column toggles.
										groupResizeBehavior="preserve-pixel-size"
										className="min-h-0 overflow-hidden"
										onResize={(size) => {
											// Only mark collapsed after a real collapse, never mid-drag.
											if (size.inPixels <= RAIL_COLLAPSED_MAX_PX) {
												setSidebarCollapsedState(true);
											} else if (size.inPixels >= RAIL_RECORD_MIN_PX) {
												setSidebarCollapsedState(false);
												leftWidthPxRef.current = size.inPixels;
											}
										}}
									>
										{/*
									  `isolate` (stacking context) separates the rail from the PDF
									  pane, but a whole-rail `transform-gpu` GPU layer goes
									  unpainted in WKWebView after paper open / tab switch /
									  import and only recovers on scroll. Rows use `top`, not
									  `translateY`, so no compositing layer is needed here.
									*/}
										<aside
											ref={sidebarAsideRef}
											data-vault-sidebar
											data-tablet-bottom-safe
											className="flex h-full min-h-0 flex-col overflow-clip bg-sidebar isolate"
										>
											{unifiedChrome ? (
												<SidebarNavigation variant="rail" />
											) : null}
											<VaultSidebar />
										</aside>
									</ResizablePanel>

									{/*
									  Keep the Separator mounted while the rail is collapsed.
									  Unmounting it as part of the collapse leaves
									  react-resizable-panels with a stale layout: expand() /
									  resize() then fail silently and the separator cannot be
									  dragged again (#1163). Hide it with layout-neutral classes
									  instead.
									*/}
									<ResizableHandle
										data-tablet-gesture-handle={
											tabletWorkspace && !sidebarCollapsed ? "" : undefined
										}
										className={cn(
											sidebarCollapsed && "pointer-events-none w-0 opacity-0",
										)}
										disabled={sidebarCollapsed}
										onDoubleClick={() => commitRailReset("left")}
										onPointerDown={() => {
											isResizingRightRef.current = false;
										}}
										onKeyDown={() => {
											isResizingRightRef.current = false;
										}}
									/>
								</Fragment>
							) : null}

							<ResizablePanel
								id="source"
								panelRef={sourcePanelRef}
								minSize={200}
								collapsible
								collapsedSize={0}
								className="min-h-0 min-w-0 overflow-hidden"
							>
								<div
									ref={editorPaneRef}
									className="flex h-full min-h-0 min-w-0 flex-col overflow-hidden"
								>
									{/* Document panels + library toolbar live inside dockview. */}
									{!vaultPath ? (
										<WelcomeCenter />
									) : (
										<div className="relative h-full min-h-0 flex-1 overflow-hidden">
											<WorkspaceHost
												windowControls={
													!immersiveReading && unifiedChrome ? (
														<AppTitleBar
															embedded
															drawer={drawer}
															onDrawer={useDrawers ? toggleDrawer : undefined}
														/>
													) : undefined
												}
												sidebarControls={
													!immersiveReading &&
													unifiedChrome &&
													(sidebarCollapsed || useDrawers) ? (
														<SidebarNavigation
															variant="dock"
															drawerOpen={drawer === "vault"}
															onToggleDrawer={
																useDrawers
																	? () => toggleDrawer("vault")
																	: undefined
															}
														/>
													) : undefined
												}
											/>
											<WritingDialogs />
											{tabletWorkspace && immersiveReading && (
												<Button
													type="button"
													variant="outline"
													size="icon-sm"
													className="absolute top-3 right-3 z-40"
													aria-label={t("titlebar.exitImmersive")}
													data-ui-action="workspace.fullscreen.exit"
													onClick={toggleImmersiveReading}
												>
													<Minimize2 className="size-3.5" aria-hidden />
												</Button>
											)}
											{immersiveReading && (
												<Button
													type="button"
													variant="outline"
													size="icon-sm"
													data-fullscreen-agent
													data-ui-action="workspace.fullscreen.agent"
													aria-label={t("labels.aiSidebar")}
													title={t("labels.aiSidebar")}
													aria-pressed={rightSidebarOpen}
													className={cn(
														"absolute right-3 bottom-[calc(3rem+var(--tablet-gesture-bottom,0px))] z-40 transition-opacity motion-reduce:transition-none",
														!fullscreenControlsVisible &&
															"pointer-events-none opacity-0 focus-visible:pointer-events-auto focus-visible:opacity-100",
													)}
													onClick={toggleChat}
												>
													<MessageCircle className="size-3.5" aria-hidden />
												</Button>
											)}
										</div>
									)}
								</div>
							</ResizablePanel>

							{/* Right sidebar: always mounted + collapsible (same as left).
							    Its Separator stays mounted too (see the left rail above). */}
							{!useDrawers && (
								<Fragment>
									<ResizableHandle
										aria-label={t("agent:composer.resizeSidebar")}
										data-tablet-gesture-handle={
											tabletWorkspace && rightSidebarOpen ? "" : undefined
										}
										data-ui-action="agent.sidebar.resize"
										className={cn(
											!rightSidebarOpen && "pointer-events-none w-0 opacity-0",
										)}
										disabled={!rightSidebarOpen}
										onDoubleClick={() => commitRailReset("right")}
										onPointerDown={() => {
											isResizingRightRef.current = true;
										}}
										onKeyDown={() => {
											isResizingRightRef.current = true;
										}}
									/>
									<ResizablePanel
										id="right-sidebar"
										panelRef={rightSidebarPanelRef}
										defaultSize={rightSidebarOpen ? initialRightPx : 0}
										minSize={RIGHT_SIDEBAR_MIN_PX}
										maxSize={`${Math.round(RIGHT_SIDEBAR_MAX_RATIO * 100)}%`}
										collapsible
										collapsedSize={0}
										groupResizeBehavior="preserve-pixel-size"
										className="min-h-0 overflow-hidden"
										onResize={(size) => {
											if (size.inPixels <= RAIL_COLLAPSED_MAX_PX) {
												setRightSidebarOpenState(false);
											} else if (size.inPixels >= RAIL_RECORD_MIN_PX) {
												setRightSidebarOpenState(true);
												rightWidthPxRef.current = size.inPixels;
											}
										}}
									>
										<WindowCaptionInRailContext.Provider value={captionInRail}>
											<RightSidebar />
										</WindowCaptionInRailContext.Provider>
									</ResizablePanel>
								</Fragment>
							)}
						</ResizableGroup>
					</ErrorBoundary>

					<AppDialogs />

					{!immersiveReading && <BackgroundTasksPanel />}

					{/* First-run setup wizard (Raycast-style full-window overlay). */}
					{tabletWorkspace ? (
						<>
							<TabletVaultConnection />
							<TabletSettings />
						</>
					) : (
						<OnboardingRoot />
					)}
					{useDrawers && (
						<Dialog
							open={drawer !== null}
							onOpenChange={(open) => {
								if (!open) setDrawer(null);
							}}
						>
							<DialogContent
								data-tablet-drawer={drawer ?? undefined}
								data-tablet-bottom-safe={drawer === "vault" ? "" : undefined}
								showCloseButton={false}
								className={cn(
									"top-0 h-dvh w-[min(90vw,24rem)] translate-x-0 translate-y-0 gap-0 rounded-none bg-sidebar p-0",
									drawer === "agent" ? "right-0 left-auto" : "left-0",
								)}
							>
								<DialogTitle className="sr-only">
									{drawer === "agent"
										? t("labels.aiSidebar")
										: t("vault.switchVault")}
								</DialogTitle>
								{drawer === "agent" ? (
									<RightSidebar forceOpen />
								) : (
									<VaultSidebar />
								)}
							</DialogContent>
						</Dialog>
					)}
				</div>
			</WikiNavProvider>
		</HintModeProvider>
	);
}
