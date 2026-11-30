import i18n from "@/i18n";
import { notifyError } from "@/lib/core/notify";

/**
 * Open a LaTeX-source translation panel to the right of the referenced paper
 * panel. Stub: the full implementation will compile / translate the arXiv LaTeX
 * source and present it in a dual-pane reader.
 *
 * KEPT WITHOUT AN ENTRY POINT. Its only caller used to be the reading-view
 * switch's `dualPaneSource === "latex"` branch. The three-way reading view
 * (原文 / 译文 / 对照) replaced `translate.displayMode` and `dualPaneSource`
 * entirely, so nothing reaches this function today and it reports
 * 「暂不可用」 if called.
 *
 * When the LaTeX-source comparison lands, hang it on the 对照 mode: 对照 already
 * opens the paired translation pane, and the left pane is the one that should
 * be able to show the TeX source instead of the rendered PDF. Do not reintroduce
 * a global display-mode setting for it.
 */
export function openLatexTranslationTab(
	_paperTabId: string,
	_paperAbsPath: string,
	_filename: string,
): void {
	notifyError(i18n.t("viewer:pdf.latexTranslation.unavailable"));
}
