import { memo } from "react";
import {
	FiguresOverlayToggle,
	FiguresPanel,
} from "@/components/viewer/panels/figures-panel";
import {
	PDF_CHROME_CHIP,
	PDF_SIDE_PANEL,
} from "@/components/viewer/pdf/chrome/pdf-chrome-surface";
import { PdfForceLayoutButton } from "@/components/viewer/pdf/chrome/pdf-force-layout-button";
import { cn } from "@/lib/core/utils";
import type { PdfLayoutRegion } from "@/lib/pdf/layout";

type PdfFiguresPanelProps = {
	documentId: string;
	paperAbsPath?: string | null;
	paperRelPath?: string | null;
	analyzing?: boolean;
	/** Remote arXiv papers have no local PDF sidecar to replace. */
	isRemotePaper?: boolean;
	onAnalyze: () => void;
	onJump: (region: PdfLayoutRegion) => void;
	onRenderThumb: (region: PdfLayoutRegion) => Promise<{
		mimeType: string;
		data: string;
	} | null>;
};

/** Left-side layout analysis panel in the shared viewer rail. */
export const PdfFiguresPanel = memo(function PdfFiguresPanel({
	documentId,
	paperAbsPath,
	paperRelPath,
	analyzing,
	isRemotePaper = false,
	onAnalyze,
	onJump,
	onRenderThumb,
}: PdfFiguresPanelProps) {
	return (
		<aside
			data-pdf-chrome
			data-pdf-side-panel
			className={cn("flex flex-col overflow-hidden", PDF_SIDE_PANEL)}
		>
			<div className="flex shrink-0 items-center justify-end gap-1 px-3 pb-2 empty:hidden">
				<PdfForceLayoutButton
					paperAbsPath={paperAbsPath}
					paperRelPath={paperRelPath}
					isRemotePaper={isRemotePaper}
					className={cn(
						"flex h-7 items-center rounded-lg p-0.5",
						PDF_CHROME_CHIP,
					)}
				/>
				<FiguresOverlayToggle
					documentId={documentId}
					className={cn(
						"flex h-7 items-center rounded-lg p-0.5",
						PDF_CHROME_CHIP,
					)}
				/>
			</div>
			<FiguresPanel
				documentId={documentId}
				paperAbsPath={paperAbsPath}
				paperRelPath={paperRelPath}
				viewerReady
				analyzing={analyzing}
				onAnalyze={onAnalyze}
				onJump={onJump}
				onRenderThumb={onRenderThumb}
				className="min-h-0 flex-1"
				compact
			/>
		</aside>
	);
});
