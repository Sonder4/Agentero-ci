import { LoaderCircle } from "lucide-react";
import {
	lazy,
	Suspense,
	useCallback,
	useEffect,
	useRef,
	useState,
} from "react";
import { useTranslation } from "react-i18next";
import {
	type NotesVersion,
	overwriteReaderNotes,
	readReaderNotes,
	type SaveNotesResult,
	saveReaderNotes,
} from "@/components/mobile/reader-notes";
import type { MobileReaderMode } from "@/components/mobile/types";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import { loadBridgePaperPdf } from "@/lib/bridge/pdf";
import { errorText } from "@/lib/core/error";
import { notifyError } from "@/lib/core/notify";
import { cn } from "@/lib/core/utils";
import { paperRemoteAssetsFromMetadata } from "@/lib/paper";
import type { PaperMetadata } from "@/lib/paper/types";

const MobilePdfViewer = lazy(() =>
	import("@/components/viewer/pdf/pdf-viewer").then((module) => ({
		default: module.PdfViewer,
	})),
);

export function MobileReaderPage({
	paper,
	mode,
}: {
	paper: PaperMetadata;
	mode: MobileReaderMode;
}) {
	const { t } = useTranslation("mobile");
	const [notes, setNotes] = useState("");
	// Version of NOTES.md as last read or saved; sent back on save so an edit
	// made on the computer in between is reported instead of overwritten.
	const versionRef = useRef<NotesVersion>(null);
	const [conflict, setConflict] = useState(false);
	const [saving, setSaving] = useState(false);
	const [pdfSource, setPdfSource] = useState<string | null>(null);
	const [pdfBytes, setPdfBytes] = useState<ArrayBuffer | null>(null);
	const [pdfError, setPdfError] = useState<string | null>(null);

	const loadNotes = useCallback(
		async (isActive: () => boolean = () => true) => {
			if (!paper.path) return;
			try {
				const next = await readReaderNotes(paper.path);
				if (!isActive()) return;
				versionRef.current = next.version;
				setNotes(next.content);
				setConflict(false);
			} catch {
				// Unknown version: a later save sends null and conflicts with an
				// existing file rather than overwriting it.
			}
		},
		[paper.path],
	);

	useEffect(() => {
		setNotes("");
		versionRef.current = null;
		setConflict(false);
		setPdfSource(null);
		setPdfBytes(null);
		setPdfError(null);
		let active = true;
		void loadNotes(() => active);

		const remotePdf = paperRemoteAssetsFromMetadata(paper).pdfUrl;
		const loadPdf = async () => {
			if (remotePdf) {
				try {
					const response = await fetch(remotePdf, {
						method: "HEAD",
						redirect: "follow",
					});
					if (response.ok) {
						if (active) setPdfSource(remotePdf);
						return;
					}
				} catch {
					// Fall back to the encrypted Bridge transfer below.
				}
			}

			if (!paper.path) {
				if (active) setPdfError(t("reader.pdfUnavailable"));
				return;
			}
			try {
				const blob = await loadBridgePaperPdf(paper.path);
				const bytes = await blob.arrayBuffer();
				if (active) setPdfBytes(bytes);
			} catch (error) {
				if (!active) return;
				setPdfError(
					error instanceof Error ? error.message : t("reader.pdfUnavailable"),
				);
			}
		};
		void loadPdf();
		return () => {
			active = false;
		};
	}, [paper, t, loadNotes]);

	const runSave = async (
		write: (path: string) => Promise<SaveNotesResult>,
	): Promise<void> => {
		if (!paper.path) return;
		setSaving(true);
		try {
			const result = await write(paper.path);
			if (result.status === "conflict") {
				setConflict(true);
				return;
			}
			versionRef.current = result.version;
			setConflict(false);
		} catch (error) {
			notifyError(t("reader.saveFailed"), { description: errorText(error) });
		} finally {
			setSaving(false);
		}
	};
	const save = () =>
		runSave((path) => saveReaderNotes(path, notes, versionRef.current));
	const overwrite = () => runSave((path) => overwriteReaderNotes(path, notes));
	const reload = () => {
		setConflict(false);
		void loadNotes();
	};
	const pdf = (
		<MobilePdfPreview
			source={pdfSource}
			bytes={pdfBytes}
			error={pdfError}
			docId={`bridge:${paper.id}`}
			paperPath={paper.path ?? null}
		/>
	);
	const notesEditor = (
		<div className="relative flex h-full min-h-0 flex-1 flex-col">
			<div className="min-h-0 flex-1 overflow-y-auto pb-20">
				<Textarea
					value={notes}
					onChange={(event) => setNotes(event.target.value)}
					className="min-h-full w-full resize-none overflow-y-auto rounded-none border-0 p-4 font-mono text-base leading-6 shadow-none field-sizing-fixed focus-visible:ring-0 md:px-6 md:text-base"
				/>
			</div>
			<footer className="pointer-events-none absolute inset-x-0 bottom-0 flex flex-col gap-2 border-t bg-background/95 px-4 py-3 backdrop-blur md:px-6">
				{conflict ? (
					<div
						role="alert"
						data-mobile-notes-conflict
						className="pointer-events-auto flex flex-wrap items-center gap-2 text-sm"
					>
						<p className="min-w-0 flex-1 break-words text-destructive">
							{t("reader.conflict")}
						</p>
						<Button
							type="button"
							size="sm"
							variant="outline"
							disabled={saving}
							data-ui-action="mobile.reader.notes.reload"
							onClick={reload}
						>
							{t("reader.reload")}
						</Button>
						<Button
							type="button"
							size="sm"
							variant="destructive"
							disabled={saving}
							data-ui-action="mobile.reader.notes.overwrite"
							onClick={() => void overwrite()}
						>
							{t("reader.overwrite")}
						</Button>
					</div>
				) : null}
				<div className="flex justify-end">
					<Button
						size="sm"
						className="pointer-events-auto"
						disabled={saving}
						data-ui-action="mobile.reader.notes.save"
						onClick={() => void save()}
					>
						{saving ? <LoaderCircle className="size-3.5 animate-spin" /> : null}
						{saving ? t("reader.saving") : t("reader.save")}
					</Button>
				</div>
			</footer>
		</div>
	);
	// One viewer and one editor for every width; only their visibility changes.
	// A second mounted viewer registers the same PDF commands again, which throws.
	const pane = (shown: MobileReaderMode) =>
		cn("h-full min-h-0 min-w-0", mode !== shown && "hidden md:block");
	return (
		<section className="h-full min-h-0 md:grid md:grid-cols-2 md:grid-rows-1 md:divide-x">
			<div className={pane("pdf")}>{pdf}</div>
			<div className={pane("notes")}>{notesEditor}</div>
		</section>
	);
}

function MobilePdfPreview({
	source,
	bytes,
	error,
	docId,
	paperPath,
}: {
	source: string | null;
	bytes: ArrayBuffer | null;
	error: string | null;
	docId: string;
	paperPath: string | null;
}) {
	const { t } = useTranslation("mobile");
	if (error) {
		return (
			<div className="grid h-full place-items-center p-6 text-center text-muted-foreground text-sm">
				{error || t("reader.pdfUnavailable")}
			</div>
		);
	}
	if (!source && !bytes) {
		return (
			<div className="grid h-full place-items-center gap-2 text-muted-foreground text-sm">
				<LoaderCircle className="size-5 animate-spin" />
				{t("reader.loadingPdf")}
			</div>
		);
	}
	return (
		<div className="h-full min-h-0">
			<Suspense
				fallback={
					<div className="grid h-full place-items-center">
						<LoaderCircle className="size-5 animate-spin text-muted-foreground" />
					</div>
				}
			>
				<MobilePdfViewer
					source={source}
					sourceBytes={bytes}
					docId={docId}
					paperRelPath={paperPath}
					className="h-full"
				/>
			</Suspense>
		</div>
	);
}
