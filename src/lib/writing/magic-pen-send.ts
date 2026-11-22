/**
 * What a magic-pen pick does. A note goes to the Agent rail at once with the
 * selection; the wheel's center puts the selection in the composer for the
 * author's own instruction, as "Rewrite with Agent" does. A PDF selection
 * carries its LaTeX file and lines, found through SyncTeX.
 */

import i18n from "@/i18n";
import { presentAgentComposer } from "@/lib/agent/composer-focus";
import { setPendingAgentComposerPrompt } from "@/lib/agent/composer-seed";
import { queueRailPrompt } from "@/lib/agent/rail-prompts";
import {
	createSelectionContext,
	pinSelection,
	type SelectionInput,
} from "@/lib/agent/selection-store";
import { errorText } from "@/lib/core/error";
import { logger } from "@/lib/core/logger";
import { notifyError } from "@/lib/core/notify";
import type { PdfVisualNormalizedRect } from "@/lib/pdf-visual/types";
import { openRightTabInRail, uiStore } from "@/lib/shell/ui-store";
import { syncTexBackward } from "@/lib/tex/host";
import {
	type MagicNote,
	type MagicTarget,
	magicPenStore,
	presetMagicNotes,
	resolveMagicNotes,
} from "@/lib/writing/magic-pen";

/** The notes as the wheel shows them now, outside React. */
export function currentMagicNotes(): MagicNote[] {
	return resolveMagicNotes(
		magicPenStore.getState().saved,
		presetMagicNotes((key) => i18n.t(key as never)),
	);
}

/** Send `note` for the selection as one Agent turn in the rail. */
export async function sendMagicNote(
	note: MagicNote,
	target: MagicTarget,
): Promise<void> {
	const selection = createSelectionContext(await target.selection);
	if (!selection) return;
	// The queue lives in the main window's rail; a popped-out Agent window
	// cannot take it.
	if (uiStore.getState().featurePoppedOut.agent) {
		logger.warn("magic pen: Agent is in its own window", { note: note.id });
		notifyError(i18n.t("sidebar:writing.magic.agentWindow"));
		return;
	}
	openRightTabInRail("agent");
	queueRailPrompt({ text: note.instruction, selections: [selection] });
	logger.info("magic pen: note queued", {
		note: note.id,
		source: selection.sourcePath,
		lineFrom: selection.lineFrom,
		lineTo: selection.lineTo,
	});
}

/** Put the selection in the composer for the author's own instruction. */
export async function writeOwnMagicNote(target: MagicTarget): Promise<void> {
	const selection = createSelectionContext(await target.selection);
	if (!selection) return;
	pinSelection(selection);
	setPendingAgentComposerPrompt(i18n.t("viewer:selection.rewritePrompt"));
	presentAgentComposer({ preserveCaret: true });
}

/**
 * A selection on a writing PDF. Its LaTeX lines come from SyncTeX at the
 * first and last selected line; without them the quote keeps its PDF page.
 */
export function pdfMagicTarget(input: {
	quote: string;
	page: number;
	rects: readonly PdfVisualNormalizedRect[];
	paperPath: string;
	pdfPath: string | null;
	pageSize: { width: number; height: number } | null;
}): MagicTarget {
	const fallback: SelectionInput = {
		text: input.quote,
		sourcePath: input.paperPath,
		origin: "pdf",
		page: input.page,
	};
	return {
		quote: input.quote,
		selection: texSource(input).then(
			(source) => source ?? fallback,
			(error: unknown) => {
				logger.warn("magic pen: SyncTeX lookup failed", {
					page: input.page,
					error: errorText(error),
				});
				return fallback;
			},
		),
	};
}

async function texSource(input: {
	quote: string;
	page: number;
	rects: readonly PdfVisualNormalizedRect[];
	pdfPath: string | null;
	pageSize: { width: number; height: number } | null;
}): Promise<SelectionInput | null> {
	const { pdfPath, pageSize, rects } = input;
	const first = rects[0];
	const last = rects[rects.length - 1];
	if (!pdfPath || !pageSize || !first || !last) return null;
	const lookup = (rect: PdfVisualNormalizedRect) =>
		syncTexBackward(
			pdfPath,
			input.page,
			(rect.x + rect.w / 2) * pageSize.width,
			(rect.y + rect.h / 2) * pageSize.height,
		);
	const [start, end] = await Promise.all([lookup(first), lookup(last)]);
	if (!start) {
		logger.warn("magic pen: no LaTeX source for the selection", {
			page: input.page,
		});
		return null;
	}
	const endLine = end && end.path === start.path ? end.line : start.line;
	return {
		text: input.quote,
		sourcePath: start.path,
		origin: "markdown",
		surface: "text",
		lineFrom: Math.min(start.line, endLine),
		lineTo: Math.max(start.line, endLine),
	};
}
