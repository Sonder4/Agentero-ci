import type { PdfBookmarkObject } from "@embedpdf/models";
import { BookMarked, Boxes, Eraser, List } from "lucide-react";
import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import {
	Tooltip,
	TooltipContent,
	TooltipProvider,
	TooltipTrigger,
} from "@/components/ui/tooltip";
import {
	PDF_CHROME_CHIP,
	PDF_CHROME_VIS,
	PDF_CHROME_VIS_HIDE,
	PDF_CHROME_VIS_SHOW,
} from "@/components/viewer/pdf/chrome/pdf-chrome-surface";
import type { PdfLeftPanel } from "@/components/viewer/pdf/hooks/use-pdf-left-panels";
import { isTabletWorkspace } from "@/lib/core/tauri";
import { cn } from "@/lib/core/utils";
import { registerCommand } from "@/lib/shell/commands/registry";

type PdfLeftToolbarProps = {
	outline: PdfBookmarkObject[];
	canEditBookmarks?: boolean;
	/** Which left rail is open; the buttons reflect one shared slot. */
	activePanel: PdfLeftPanel | null;
	onTogglePanel: (panel: PdfLeftPanel) => void;
	paperPath: string | null;
	analyzing?: boolean;
	/** Auto show/hide driven by scroll + pointer proximity (issue #400). */
	visible: boolean;
	/** The active document owns the window’s PDF commands. */
	registerCommands?: boolean;
	/** True for remote papers with no local sidecar. */
	isRemotePaper?: boolean;
	/** True for PDFs outside papers/: no figures/layout-analysis entry. */
	plainViewer?: boolean;
	/**
	 * Tablet ink: toggles the eraser while handwriting is armed. Absent when
	 * the viewer has no ink sidecar (desktop reading, loose PDFs).
	 */
	onToggleEraser?: () => void;
	eraser?: boolean;
};

/** Top-left toggle group: outline, references, figures. Buttons are only
 *  rendered when their feature is available, and the flex layout keeps the
 *  visible ones aligned without fixed left-offset magic numbers. */
export function PdfLeftToolbar({
	outline,
	canEditBookmarks = false,
	activePanel,
	onTogglePanel,
	paperPath,
	analyzing,
	visible,
	registerCommands = false,
	isRemotePaper = false,
	plainViewer = false,
	onToggleEraser,
	eraser = false,
}: PdfLeftToolbarProps) {
	const { t } = useTranslation("viewer");
	const hasOutline = outline.length > 0 || canEditBookmarks;
	// Touch has no hover to reveal the rail again. Immersive mode still
	// unmounts this toolbar at the viewer boundary.
	const presented = visible || isTabletWorkspace();
	const figuresAvailable = !plainViewer && !analyzing && !isRemotePaper;

	useEffect(() => {
		if (!registerCommands) return;
		const disposers: (() => void)[] = [];
		const addPanel = (panel: PdfLeftPanel, title: string) => {
			disposers.push(
				registerCommand({
					id: `pdf.panels.${panel}.toggle`,
					title,
					run: () => onTogglePanel(panel),
				}),
			);
		};
		if (hasOutline) addPanel("outline", t("pdf.outline"));
		if (paperPath) addPanel("references", t("references.title"));
		if (figuresAvailable) addPanel("figures", t("figures.title"));
		if (onToggleEraser) {
			disposers.push(
				registerCommand({
					id: "pdf.ink.eraser.toggle",
					title: t("pdf.tabletEraser"),
					run: onToggleEraser,
				}),
			);
		}
		return () => {
			for (const dispose of disposers) dispose();
		};
	}, [
		registerCommands,
		hasOutline,
		paperPath,
		figuresAvailable,
		onTogglePanel,
		onToggleEraser,
		t,
	]);

	return (
		<div
			className={cn(
				"pointer-events-none absolute top-2 left-3 z-30 origin-top-left",
				PDF_CHROME_VIS,
				presented ? PDF_CHROME_VIS_SHOW : PDF_CHROME_VIS_HIDE,
			)}
		>
			<TooltipProvider delayDuration={200}>
				<div
					data-pdf-chrome
					data-pdf-left-chrome
					className={cn(
						"flex h-7 select-none items-center gap-0.5 rounded-lg p-0.5",
						PDF_CHROME_CHIP,
						presented ? "pointer-events-auto" : "pointer-events-none",
					)}
				>
					{hasOutline ? (
						<Tooltip>
							<TooltipTrigger asChild>
								<Button
									type="button"
									size="icon-xs"
									variant={activePanel === "outline" ? "secondary" : "ghost"}
									aria-label={t("pdf.outline")}
									aria-pressed={activePanel === "outline"}
									aria-expanded={activePanel === "outline"}
									data-ui-action="pdf.panels.outline.toggle"
									onClick={() => onTogglePanel("outline")}
								>
									<List className="size-3.5" />
								</Button>
							</TooltipTrigger>
							<TooltipContent side="bottom">{t("pdf.outline")}</TooltipContent>
						</Tooltip>
					) : null}
					{paperPath ? (
						<Tooltip>
							<TooltipTrigger asChild>
								<Button
									type="button"
									size="icon-xs"
									variant={activePanel === "references" ? "secondary" : "ghost"}
									aria-label={t("references.title")}
									aria-pressed={activePanel === "references"}
									aria-expanded={activePanel === "references"}
									data-ui-action="pdf.panels.references.toggle"
									onClick={() => onTogglePanel("references")}
								>
									<BookMarked className="size-3.5" />
								</Button>
							</TooltipTrigger>
							<TooltipContent side="bottom">
								{t("references.title")}
							</TooltipContent>
						</Tooltip>
					) : null}
					{!plainViewer ? (
						<Tooltip>
							<TooltipTrigger asChild>
								<Button
									type="button"
									size="icon-xs"
									variant={activePanel === "figures" ? "secondary" : "ghost"}
									aria-label={t("figures.title")}
									aria-pressed={activePanel === "figures"}
									aria-expanded={activePanel === "figures"}
									data-ui-action="pdf.panels.figures.toggle"
									disabled={!figuresAvailable}
									onClick={() => onTogglePanel("figures")}
								>
									<Boxes className="size-3.5" />
								</Button>
							</TooltipTrigger>
							<TooltipContent side="bottom">
								{t("figures.title")}
							</TooltipContent>
						</Tooltip>
					) : null}
					{onToggleEraser ? (
						<Tooltip>
							<TooltipTrigger asChild>
								<Button
									type="button"
									size="icon-xs"
									variant={eraser ? "secondary" : "ghost"}
									aria-label={t("pdf.tabletEraser")}
									aria-pressed={eraser}
									data-ui-action="pdf.ink.eraser.toggle"
									onClick={onToggleEraser}
								>
									<Eraser className="size-3.5" />
								</Button>
							</TooltipTrigger>
							<TooltipContent side="bottom">
								{t("pdf.tabletEraser")}
							</TooltipContent>
						</Tooltip>
					) : null}
				</div>
			</TooltipProvider>
		</div>
	);
}
