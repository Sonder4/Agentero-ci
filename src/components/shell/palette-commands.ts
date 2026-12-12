/**
 * Built-in palette commands. They close over the action modules (all stable),
 * so this list is a module constant. Importing the module registers them as
 * builtins; the live palette reads `listCommands()`.
 */

import { fileTreeHandle } from "@/components/shell/file-tree-registry";
import { presentAgentComposer } from "@/lib/agent/composer-focus";
import { selectionChatStore } from "@/lib/agent/selection-chat-store";
import {
	pinActiveSelection,
	selectionStore,
} from "@/lib/agent/selection-store";
import { markdownDocumentQuote } from "@/lib/chatgpt/document-quote";
import { openChatGptQuote, openChatGptSidebar } from "@/lib/chatgpt/window";
import { isMacOS, isTabletWorkspace, isWindows } from "@/lib/core/tauri";
import { openMagicWand } from "@/lib/paper/import-actions";
import { refreshLibrary } from "@/lib/paper/library-store";
import {
	canLoadDevelopmentPlugin,
	hasDevelopmentPlugins,
	loadDevelopmentPlugin,
	unloadDevelopmentPlugins,
} from "@/lib/plugins/development";
import { pluginsSurfaceEnabled } from "@/lib/plugins/visibility";
import { registerBuiltinCommands } from "@/lib/shell/commands/registry";
import type { AppCommand } from "@/lib/shell/commands/types";
import {
	closeSettingsWindow,
	openSettingsWindow,
} from "@/lib/shell/settings-window";
import { layout, toggleSidebar, uiStore } from "@/lib/shell/ui-store";
import { toggleAiSidebarMode, toggleChat } from "@/lib/shell/ui-window-actions";
import { getActiveTexEditor } from "@/lib/tex/editor-navigation";
import {
	createNewVault,
	openSelectedInTerminal,
	openVault,
	refreshAll,
	revealSelectedInFinder,
} from "@/lib/vault/actions";
import { getVaultPath } from "@/lib/vault/store";
import {
	closeTabOrWindow,
	cycleActiveGroupTab,
	cycleActiveTab,
	reopenClosedTab,
	selectLibrary,
	splitActivePane,
} from "@/lib/workspace/actions";
import {
	activeMarkdownEditorId,
	toggleActiveMarkdownSource,
} from "@/lib/workspace/markdown-source-toggle";
import { toggleWorkspaceMode } from "@/lib/workspace/mode-switch";
import {
	openExperimentsBoard,
	openTerminalTab,
} from "@/lib/workspace/navigation";
import { getActiveTab } from "@/lib/workspace/store";
import { resolveActivePdfHandle } from "@/lib/workspace/viewer/pdf-viewer-registry";
import {
	hasWritingSourcePanel,
	toggleWritingSource,
} from "@/lib/writing/source-panel";

const hasVault = () => Boolean(getVaultPath());
const selectedQuote = () =>
	selectionChatStore.getState().draft?.selection ??
	selectionStore.getState().active;

export const paletteCommands: AppCommand[] = [
	{
		id: "chatgpt.selection.ask",
		titleKey: "viewer:selection.openInChatGpt",
		categoryKey: "commands.catApp",
		when: () => markdownDocumentQuote(getActiveTab()) != null,
		run: () => {
			const quote = markdownDocumentQuote(getActiveTab());
			if (quote) return openChatGptQuote(quote.text, quote);
		},
	},
	{
		id: "chatgpt.open",
		titleKey: "commands.chatgptOpen",
		categoryKey: "commands.catApp",
		keywords: ["chatgpt", "openai", "chat"],
		run: () => openChatGptSidebar(),
	},
	{
		id: "chatgpt.askSelection",
		titleKey: "commands.chatgptAskSelection",
		categoryKey: "commands.catApp",
		when: () => selectedQuote() != null,
		run: () => {
			const selection = selectedQuote();
			if (selection) return openChatGptQuote(selection.text, selection);
		},
	},
	{
		id: "plugins.loadDevelopment",
		titleKey: "commands.pluginsLoadDevelopment",
		categoryKey: "commands.catApp",
		when: () => pluginsSurfaceEnabled && canLoadDevelopmentPlugin(),
		run: loadDevelopmentPlugin,
	},
	{
		id: "plugins.unloadDevelopment",
		titleKey: "commands.pluginsUnloadDevelopment",
		categoryKey: "commands.catApp",
		when: () => pluginsSurfaceEnabled && hasDevelopmentPlugins(),
		run: unloadDevelopmentPlugins,
	},
	{
		id: "settings.open",
		titleKey: "commands.settingsOpen",
		categoryKey: "commands.catApp",
		keywords: ["preferences", "settings"],
		run: () => openSettingsWindow(),
	},
	{
		id: "settings.close",
		titleKey: "commands.settingsClose",
		categoryKey: "commands.catApp",
		when: () => uiStore.getState().settingsOpen,
		run: () => closeSettingsWindow(),
	},
	{
		id: "vault.open",
		titleKey: "commands.vaultOpen",
		categoryKey: "commands.catVault",
		run: () => void openVault(),
	},
	{
		id: "vault.create",
		titleKey: "commands.vaultCreate",
		categoryKey: "commands.catVault",
		run: () => void createNewVault(),
	},
	{
		id: "vault.refresh",
		titleKey: "commands.vaultRefresh",
		categoryKey: "commands.catVault",
		when: hasVault,
		run: () => refreshAll(),
	},
	{
		id: "vault.reveal",
		get titleKey() {
			return isMacOS()
				? "commands.vaultReveal"
				: isWindows()
					? "commands.vaultRevealWindows"
					: "commands.vaultRevealFileManager";
		},
		categoryKey: "commands.catVault",
		when: hasVault,
		run: () => revealSelectedInFinder(),
	},
	{
		id: "vault.terminal",
		titleKey: "commands.vaultTerminal",
		categoryKey: "commands.catVault",
		when: () => !isTabletWorkspace() && hasVault(),
		run: () => openSelectedInTerminal(),
	},
	{
		id: "vault.collapseTreeCurrent",
		titleKey: "commands.vaultCollapseTreeCurrent",
		categoryKey: "commands.catVault",
		when: hasVault,
		keywords: ["collapse", "folder", "tree", "fold"],
		run: () => fileTreeHandle()?.collapseSelected(),
	},
	{
		id: "vault.collapseTreeDefault",
		titleKey: "commands.vaultCollapseTreeDefault",
		categoryKey: "commands.catVault",
		when: hasVault,
		keywords: ["collapse", "default", "papers", "tree", "fold"],
		run: () => fileTreeHandle()?.collapseToDefault(),
	},
	{
		id: "view.toggleSidebar",
		titleKey: "commands.viewToggleSidebar",
		categoryKey: "commands.catView",
		run: () => toggleSidebar(),
	},
	{
		id: "workspace.toggleMode",
		titleKey: "commands.workspaceToggleMode",
		categoryKey: "commands.catView",
		when: hasVault,
		keywords: ["writing", "research", "mode", "写作", "阅读"],
		run: () => toggleWorkspaceMode(),
	},
	{
		id: "view.toggleChat",
		titleKey: "commands.viewToggleChat",
		categoryKey: "commands.catView",
		keywords: ["agent", "chat"],
		run: () => toggleChat(),
	},
	{
		id: "ai.sidebar.mode.toggle",
		titleKey: "commands.aiSidebarModeToggle",
		categoryKey: "commands.catView",
		keywords: ["chat", "chatgpt", "codex", "agent", "mode", "切换"],
		run: toggleAiSidebarMode,
	},
	{
		id: "view.addSelectionToChat",
		titleKey: "commands.viewAddSelectionToChat",
		categoryKey: "commands.catView",
		keywords: ["agent", "chat", "selection", "context"],
		run: () => {
			pinActiveSelection();
			presentAgentComposer();
		},
	},
	{
		id: "view.focusSidebar",
		titleKey: "commands.viewFocusSidebar",
		categoryKey: "commands.catView",
		run: () => layout()?.focusSidebar(),
	},
	{
		id: "view.focusEditor",
		titleKey: "commands.viewFocusEditor",
		categoryKey: "commands.catView",
		run: () => layout()?.focusEditorPane(),
	},
	{
		id: "view.focusNotes",
		titleKey: "commands.viewFocusNotes",
		categoryKey: "commands.catView",
		run: () => layout()?.focusNotesEditor(),
	},
	{
		id: "library.focus",
		titleKey: "commands.libraryFocus",
		categoryKey: "commands.catLibrary",
		when: hasVault,
		run: () => {
			selectLibrary();
			void refreshLibrary();
		},
	},
	{
		id: "lab.experiments",
		titleKey: "commands.labBoard",
		categoryKey: "commands.catLab",
		when: hasVault,
		run: () => openExperimentsBoard(),
	},
	{
		id: "lab.terminal",
		titleKey: "commands.labTerminal",
		categoryKey: "commands.catLab",
		when: hasVault,
		run: () => openTerminalTab(),
	},
	{
		id: "tab.close",
		titleKey: "commands.tabClose",
		categoryKey: "commands.catTab",
		run: () => closeTabOrWindow(),
	},
	{
		id: "tab.reopen",
		titleKey: "commands.tabReopen",
		categoryKey: "commands.catTab",
		keywords: ["reopen", "restore", "undo close", "recent"],
		run: () => reopenClosedTab(),
	},
	{
		id: "tab.splitPane",
		titleKey: "commands.tabSplitPane",
		categoryKey: "commands.catTab",
		run: () => splitActivePane(),
	},
	{
		id: "tab.next",
		titleKey: "commands.tabNext",
		categoryKey: "commands.catTab",
		run: () => cycleActiveTab(1),
	},
	{
		id: "tab.prev",
		titleKey: "commands.tabPrev",
		categoryKey: "commands.catTab",
		run: () => cycleActiveTab(-1),
	},
	{
		id: "tab.nextInGroup",
		titleKey: "commands.tabNextInGroup",
		categoryKey: "commands.catTab",
		run: () => cycleActiveGroupTab(1),
	},
	{
		id: "tab.prevInGroup",
		titleKey: "commands.tabPrevInGroup",
		categoryKey: "commands.catTab",
		run: () => cycleActiveGroupTab(-1),
	},
	{
		id: "editor.toggleMarkdownSource",
		titleKey: "commands.toggleMarkdownSource",
		categoryKey: "commands.catEditor",
		keywords: ["markdown", "source", "wysiwyg", "源码", "渲染"],
		when: () => activeMarkdownEditorId() !== null,
		run: () => {
			toggleActiveMarkdownSource();
		},
	},
	{
		id: "writing.source.toggle",
		titleKey: "commands.writingSourceToggle",
		categoryKey: "commands.catEditor",
		keywords: ["latex", "source", "pdf", "源码"],
		when: hasWritingSourcePanel,
		run: toggleWritingSource,
	},
	{
		id: "writing.magic.source",
		titleKey: "commands.magicSource",
		categoryKey: "commands.catEditor",
		keywords: ["magic pen", "quick note", "latex", "魔法笔", "批注"],
		when: () => {
			const editor = getActiveTexEditor();
			return (
				editor?.owner === "writing" && !editor.view.state.selection.main.empty
			);
		},
		run: () => {
			void import("@/lib/writing/magic-source").then((module) =>
				module.openMagicWheelForActiveSource(),
			);
		},
	},
	{
		id: "pdf.immersiveReading",
		titleKey: "commands.immersiveReading",
		categoryKey: "commands.catPdf",
		keywords: ["fullscreen", "immersive", "reading", "全屏", "沉浸"],
		when: () => Boolean(resolveActivePdfHandle()),
		run: () => {
			layout()?.toggleImmersiveReading();
		},
	},
	{
		id: "pdf.exportAnnotatedPdf",
		titleKey: "commands.exportAnnotatedPdf",
		categoryKey: "commands.catPdf",
		keywords: ["export", "pdf", "annotated", "highlight", "comment"],
		when: () => getActiveTab()?.mode === "pdf",
		run: () => {
			const handle = resolveActivePdfHandle();
			if (handle) void handle.exportAnnotatedPdf();
		},
	},
	{
		id: "wand.open",
		titleKey: "commands.wandOpen",
		categoryKey: "commands.catVault",
		keywords: ["import", "arxiv", "doi", "lookup"],
		when: hasVault,
		run: () => openMagicWand(),
	},
];

// Second evaluation (HMR / reimport) skips ids already registered.
registerBuiltinCommands(paletteCommands);
