import { Download } from "lucide-react";
import { memo, useCallback } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import {
	DropdownMenu,
	DropdownMenuContent,
	DropdownMenuItem,
	DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import type { PdfTranslationExport } from "@/lib/pdf/reflow/scripted-export";
import { registerDesktopPdfExport } from "@/lib/shell/commands/desktop-ui-actions";

type PdfTranslateExportButtonProps = {
	/** Mount the control only when the generated pages are ready to export. */
	onExport: PdfTranslationExport;
};

/**
 * Export control for the generated translated PDF. The reader toolbar owns it
 * in 译文; in 对照 the translation pane owns it, so both modes hand the same
 * output to the same menu instead of growing a second export surface.
 */
export const PdfTranslateExportButton = memo(function PdfTranslateExportButton({
	onExport,
}: PdfTranslateExportButtonProps) {
	const { t } = useTranslation("viewer");
	const registerExport = useCallback(
		(button: HTMLButtonElement | null) => {
			if (button) return registerDesktopPdfExport(button, onExport);
		},
		[onExport],
	);
	return (
		<DropdownMenu>
			<DropdownMenuTrigger asChild>
				<Button
					ref={registerExport}
					type="button"
					size="icon-xs"
					variant="ghost"
					aria-label={t("pdf.layoutTranslate.exportPdf")}
					data-ui-action="pdf.translate.export.menu"
				>
					<Download className="size-3.5" />
				</Button>
			</DropdownMenuTrigger>
			<DropdownMenuContent>
				<DropdownMenuItem
					data-ui-action="pdf.translate.export.translated"
					onSelect={() => onExport(false)}
				>
					{t("pdf.layoutTranslate.exportPdf")}
				</DropdownMenuItem>
				<DropdownMenuItem
					data-ui-action="pdf.translate.export.bilingual"
					onSelect={() => onExport(true)}
				>
					{t("pdf.layoutTranslate.exportDualPdf")}
				</DropdownMenuItem>
			</DropdownMenuContent>
		</DropdownMenu>
	);
});
