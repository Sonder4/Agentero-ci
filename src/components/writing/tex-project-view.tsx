/**
 * A writing project panel, PDF first as in Papilot: one toolbar row (source
 * switch, PDF / Changes, then the compile tools or the review tools) above
 * the manuscript PDF or the review's changes. The LaTeX source is a
 * collapsible pane on the left; it stays mounted while collapsed so its
 * autosave and flush keep working. Neither side can join a notes group alone.
 */
import {
	Code2,
	FileText,
	GitCompareArrows,
	Maximize2,
	Minimize2,
} from "lucide-react";
import { type ReactNode, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { usePanelRef } from "react-resizable-panels";
import { useStore } from "zustand";
import {
	ResizableGroup,
	ResizableHandle,
	ResizablePanel,
} from "@/components/ui/resizable";
import {
	createWritingSelectionGroup,
	WritingSelectionGroupContext,
} from "@/components/writing/writing-selection-group";
import { useUiStore } from "@/hooks/use-app-stores";
import { useAutoHideChrome } from "@/hooks/use-auto-hide-chrome";
import { useTexRoot } from "@/hooks/use-tex-root";
import { normalizePath } from "@/lib/core/path";
import { readJsonStorage, writeJsonStorage } from "@/lib/core/storage";
import { cn } from "@/lib/core/utils";
import { layout } from "@/lib/shell/ui-store";
import { reviewStore, setProjectView } from "@/lib/writing/review";
import { WritingReviewChanges } from "./writing-change-review";
import { ProjectPdf } from "./writing-desk";
import { WritingPdfBar } from "./writing-pdf-bar";
import { WritingReviewBar } from "./writing-review-bar";
import { WritingSyncButtons } from "./writing-sync-buttons";

const SOURCE_OPEN_KEY = "agentero.writingSourceOpen.v1";
const SOURCE_SIZE = 45;

export function TexProjectView({
	sourcePath,
	projectRoot,
	vaultPath,
	active,
	panelId,
	children,
}: {
	sourcePath: string;
	projectRoot: string;
	vaultPath: string;
	active: boolean;
	panelId: string;
	children: ReactNode;
}) {
	const { t } = useTranslation("sidebar");
	const root = useTexRoot(projectRoot) ?? projectRoot;
	const [live, setLive] = useState(false);
	const [sourceOpen, setSourceOpen] = useState(
		() => readJsonStorage<unknown>(SOURCE_OPEN_KEY, false) === true,
	);
	const [splitPosition, setSplitPosition] = useState(SOURCE_SIZE);
	const sourcePanel = usePanelRef();
	const selectionGroup = useMemo(
		() => createWritingSelectionGroup(() => sourcePanel.current?.expand()),
		[sourcePanel],
	);
	const reviewCount = useStore(reviewStore, (state) =>
		state.task && normalizePath(state.task.rootPath) === normalizePath(root)
			? state.task.hunks.length
			: null,
	);
	const view = useStore(reviewStore, (state) =>
		reviewCount === null ? "pdf" : state.view,
	);

	// Fullscreen reading: the toolbar floats over the page and only shows
	// while the pointer moves; menus and popovers keep it open.
	const immersive = useUiStore((state) => state.immersiveReading) && active;
	const rootRef = useRef<HTMLDivElement>(null);
	const chromeShown = useAutoHideChrome(
		immersive,
		rootRef,
		"[data-writing-chrome]",
	);

	const rememberSource = (open: boolean) => {
		setSourceOpen(open);
		writeJsonStorage(SOURCE_OPEN_KEY, open);
	};
	const toggleSource = () => {
		const panel = sourcePanel.current;
		if (!panel) return;
		const open = panel.isCollapsed();
		if (open) panel.expand();
		else panel.collapse();
		rememberSource(open);
	};

	return (
		<WritingSelectionGroupContext.Provider value={selectionGroup}>
			<div
				ref={rootRef}
				className="relative flex min-h-0 min-w-0 flex-1 flex-col"
			>
				<div
					data-writing-chrome
					aria-hidden={immersive && !chromeShown ? true : undefined}
					className={cn(
						"flex h-9 shrink-0 items-stretch border-b border-border bg-muted/70",
						immersive &&
							"absolute inset-x-0 top-0 z-40 bg-background/90 shadow-sm backdrop-blur transition-opacity duration-200",
						immersive && !chromeShown && "pointer-events-none opacity-0",
					)}
				>
					<div className="flex shrink-0 items-center gap-1 pl-1.5">
						<button
							type="button"
							aria-pressed={sourceOpen}
							aria-label={t("writing.sourceToggle")}
							title={t("writing.sourceToggle")}
							data-ui-action="writing.source.toggle"
							onClick={toggleSource}
							className={cn(
								"flex h-7 items-center gap-1 rounded-md px-2 text-xs outline-none transition-colors focus-visible:ring-2 focus-visible:ring-ring/50",
								sourceOpen
									? "bg-background text-foreground"
									: "text-muted-foreground hover:text-foreground",
							)}
						>
							<Code2 className="size-3.5" aria-hidden />
							{t("writing.source")}
						</button>
						{reviewCount !== null ? (
							<fieldset
								aria-label={t("writing.review.viewSwitch")}
								className="flex items-center rounded-md bg-muted p-0.5"
							>
								<ViewButton
									action="writing.view.pdf"
									pressed={view === "pdf"}
									onClick={() => setProjectView("pdf")}
								>
									<FileText className="size-3.5" aria-hidden />
									PDF
								</ViewButton>
								<ViewButton
									action="writing.view.changes"
									pressed={view === "changes"}
									onClick={() => setProjectView("changes")}
								>
									<GitCompareArrows className="size-3.5" aria-hidden />
									{t("writing.review.changes")}
									<span className="tabular-nums text-muted-foreground">
										{reviewCount}
									</span>
								</ViewButton>
							</fieldset>
						) : null}
					</div>
					{view === "changes" ? (
						<WritingReviewBar />
					) : (
						<WritingPdfBar
							rootFile={root}
							livePreview={live}
							onLivePreviewChange={setLive}
							manageSync={active}
						/>
					)}
					<div className="flex shrink-0 items-center pr-1.5">
						<button
							type="button"
							aria-pressed={immersive}
							aria-label={t(
								immersive ? "writing.fullscreenExit" : "writing.fullscreen",
							)}
							title={t(
								immersive ? "writing.fullscreenExit" : "writing.fullscreen",
							)}
							data-ui-action="writing.fullscreen"
							onClick={() => layout()?.toggleImmersiveReading()}
							className="flex size-7 items-center justify-center rounded-md text-muted-foreground outline-none transition-colors hover:bg-background hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50"
						>
							{immersive ? (
								<Minimize2 className="size-3.5" aria-hidden />
							) : (
								<Maximize2 className="size-3.5" aria-hidden />
							)}
						</button>
					</div>
				</div>
				<div className="relative min-h-0 flex-1">
					<ResizableGroup
						orientation="horizontal"
						className="h-full min-h-0"
						onLayoutChange={(layout) => {
							const size = layout["project-source"] ?? 0;
							setSplitPosition(size);
							if (size > 0 !== sourceOpen) rememberSource(size > 0);
						}}
					>
						<ResizablePanel
							id="project-source"
							panelRef={sourcePanel}
							collapsible
							collapsedSize="0"
							defaultSize={sourceOpen ? String(SOURCE_SIZE) : "0"}
							minSize="24"
							className="flex min-h-0 min-w-0 flex-col"
						>
							{children}
						</ResizablePanel>
						<ResizableHandle
							className={cn("z-30", !sourceOpen && "opacity-0")}
						/>
						<ResizablePanel
							id="project-preview"
							defaultSize={sourceOpen ? String(100 - SOURCE_SIZE) : "100"}
							minSize="30"
							className="flex min-h-0 min-w-0 flex-col"
						>
							{view === "changes" ? (
								<WritingReviewChanges />
							) : (
								<ProjectPdf
									key={root}
									rootFile={root}
									vaultPath={vaultPath}
									livePreview={live}
									active={active}
									instanceId={panelId}
								/>
							)}
						</ResizablePanel>
					</ResizableGroup>
					{sourceOpen &&
					!live &&
					view === "pdf" &&
					(!immersive || chromeShown) ? (
						<WritingSyncButtons
							activeFile={sourcePath}
							position={splitPosition}
						/>
					) : null}
				</div>
			</div>
		</WritingSelectionGroupContext.Provider>
	);
}

function ViewButton({
	action,
	pressed,
	onClick,
	children,
}: {
	action: string;
	pressed: boolean;
	onClick: () => void;
	children: ReactNode;
}) {
	return (
		<button
			type="button"
			aria-pressed={pressed}
			data-ui-action={action}
			onClick={onClick}
			className={cn(
				"flex h-6 items-center gap-1 rounded-[5px] px-2 font-medium text-xs outline-none transition-colors focus-visible:ring-2 focus-visible:ring-ring/50",
				pressed
					? "bg-background text-foreground"
					: "text-muted-foreground hover:text-foreground",
			)}
		>
			{children}
		</button>
	);
}
