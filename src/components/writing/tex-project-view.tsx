/** Source and compiled output share one workspace panel; neither can join a notes group alone. */
import { type ReactNode, useMemo, useState } from "react";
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
import { useTexRoot } from "@/hooks/use-tex-root";
import { normalizePath } from "@/lib/core/path";
import { reviewStore } from "@/lib/writing/review";
import { WritingChangeReview } from "./writing-change-review";
import { ProjectPdf } from "./writing-desk";
import { WritingPdfBar } from "./writing-pdf-bar";
import { WritingSyncButtons } from "./writing-sync-buttons";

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
	const root = useTexRoot(projectRoot) ?? projectRoot;
	const [live, setLive] = useState(false);
	const [splitPosition, setSplitPosition] = useState(58);
	const selectionGroup = useMemo(createWritingSelectionGroup, []);
	const reviewing = useStore(
		reviewStore,
		(state) =>
			state.view === "review" &&
			state.task !== null &&
			normalizePath(state.task.rootPath) === normalizePath(root),
	);
	return (
		<WritingSelectionGroupContext.Provider value={selectionGroup}>
			<div className="relative min-h-0 min-w-0 flex-1">
				<ResizableGroup
					orientation="horizontal"
					className="h-full min-h-0"
					onLayoutChange={(layout) =>
						setSplitPosition(layout["project-source"] ?? 58)
					}
				>
					<ResizablePanel
						id="project-source"
						defaultSize="58"
						minSize="24"
						className="flex min-h-0 min-w-0 flex-col"
					>
						{children}
					</ResizablePanel>
					<ResizableHandle className="z-30" />
					<ResizablePanel
						id="project-preview"
						defaultSize="42"
						minSize="20"
						className="flex min-h-0 min-w-0 flex-col"
					>
						{reviewing ? (
							<WritingChangeReview
								vaultPath={vaultPath}
								active={active}
								panelId={panelId}
							/>
						) : (
							<>
								<div className="flex h-9 shrink-0 items-stretch border-b border-border bg-muted/70">
									<WritingPdfBar
										rootFile={root}
										livePreview={live}
										onLivePreviewChange={setLive}
										manageSync={active}
									/>
								</div>
								<div className="min-h-0 flex-1">
									<ProjectPdf
										key={root}
										rootFile={root}
										vaultPath={vaultPath}
										livePreview={live}
										active={active}
										instanceId={panelId}
									/>
								</div>
							</>
						)}
					</ResizablePanel>
				</ResizableGroup>
				{!live && !reviewing && (
					<WritingSyncButtons
						activeFile={sourcePath}
						position={splitPosition}
					/>
				)}
			</div>
		</WritingSelectionGroupContext.Provider>
	);
}
