import { type RefObject, useCallback } from "react";
import { useTranslation } from "react-i18next";
import type { PdfLayoutTranslate } from "@/components/viewer/pdf/hooks/use-pdf-layout-translate";
import { notifyError } from "@/lib/core/notify";
import { type PdfViewMode, writePdfViewMode } from "@/lib/pdf/view-mode";

type ReadingViewOptions = Pick<
	PdfLayoutTranslate,
	"ensureLayoutTranslate" | "showLayoutTranslate" | "cancelLayoutTranslate"
> & {
	disabled: boolean;
	translationPaneOpen: boolean;
	paperAbsPath: string | null;
	paperKey: string | null;
	paperTitle?: string;
	baseDocId: string;
	paneCloseKeepsJobRef: RefObject<boolean>;
	setSingleViewMode: (mode: Exclude<PdfViewMode, "dual">) => void;
	onOpenTranslationTab?: (
		docId: string,
		paperPath: string,
		title: string | null,
	) => void;
	onCloseTranslationTab?: (docId: string) => void;
};

/** Handle explicit reading-mode selections from the toolbar and shortcut. */
export function useSelectPdfReadingView({
	disabled,
	translationPaneOpen,
	paperAbsPath,
	paperKey,
	paperTitle,
	baseDocId,
	paneCloseKeepsJobRef,
	setSingleViewMode,
	onOpenTranslationTab,
	onCloseTranslationTab,
	ensureLayoutTranslate,
	showLayoutTranslate,
	cancelLayoutTranslate,
}: ReadingViewOptions) {
	const { t } = useTranslation("viewer");
	return useCallback(
		(next: PdfViewMode, source: "view-switch" | "shortcut" = "view-switch") => {
			if (disabled) return;
			if (next === "dual") {
				if (!onOpenTranslationTab) return;
				if (!translationPaneOpen) {
					if (!paperAbsPath) {
						notifyError(t("pdf.viewMode.paneUnavailable"));
						return;
					}
					// 对照 always sits on the original source pane: leave 译文 first,
					// then split the translation pane out. Closing that pane later
					// falls back to this 原文 state.
					setSingleViewMode("original");
					writePdfViewMode(paperKey, "original");
					onOpenTranslationTab(baseDocId, paperAbsPath, paperTitle ?? null);
				}
				ensureLayoutTranslate({ completePending: true, source });
				return;
			}
			if (next === "original") {
				// 原文 is the "no translation" mode: close the comparison pane and
				// kill the running job so the view and the task state agree.
				paneCloseKeepsJobRef.current = false;
				if (translationPaneOpen) onCloseTranslationTab?.(baseDocId);
				setSingleViewMode("original");
				writePdfViewMode(paperKey, "original");
				cancelLayoutTranslate();
				return;
			}
			// 译文: close the comparison pane but let the translation keep running
			// (cached pages show immediately; a running job keeps streaming).
			if (translationPaneOpen) {
				paneCloseKeepsJobRef.current = true;
				onCloseTranslationTab?.(baseDocId);
			}
			setSingleViewMode("translated");
			writePdfViewMode(paperKey, "translated");
			showLayoutTranslate();
			ensureLayoutTranslate({ completePending: true, source });
		},
		[
			disabled,
			translationPaneOpen,
			paperAbsPath,
			onOpenTranslationTab,
			baseDocId,
			paperTitle,
			onCloseTranslationTab,
			paperKey,
			showLayoutTranslate,
			cancelLayoutTranslate,
			ensureLayoutTranslate,
			t,
			setSingleViewMode,
			paneCloseKeepsJobRef,
		],
	);
}
