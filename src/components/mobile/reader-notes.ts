/**
 * NOTES.md load / save for the mobile reader, over the paired computer.
 *
 * Saves are versioned: the reader keeps the version it read and sends it
 * back, so an edit made on the computer in the meantime is reported as a
 * conflict instead of being silently overwritten (the legacy
 * `vault_write_text` RPC wrote unconditionally).
 */
import { bridgeRpc } from "@/lib/bridge/client";
import { errorCode } from "@/lib/core/error";

/** Host version of a text file: its SHA-256, or null when it does not exist. */
export type NotesVersion = string | null;

export type ReaderNotes = { content: string; version: NotesVersion };

export type SaveNotesResult =
	| { status: "saved"; version: NotesVersion }
	| { status: "conflict" };

export function readerNotesPath(paperPath: string): string {
	return `${paperPath}/NOTES.md`;
}

/** Read NOTES.md with its version. A missing file reads as empty, version null. */
export async function readReaderNotes(paperPath: string): Promise<ReaderNotes> {
	try {
		const snapshot = await bridgeRpc<{ content: string; version?: string }>(
			"vault_read_text_versioned",
			{ path: readerNotesPath(paperPath) },
		);
		return { content: snapshot.content, version: snapshot.version ?? null };
	} catch (error) {
		if (isMissingFile(error)) return { content: "", version: null };
		throw error;
	}
}

/**
 * Save only if the file is still at `expectedVersion` (null: still missing).
 * A changed file yields `conflict`; other failures throw.
 */
export async function saveReaderNotes(
	paperPath: string,
	content: string,
	expectedVersion: NotesVersion,
): Promise<SaveNotesResult> {
	try {
		const result = await bridgeRpc<{ version?: string }>(
			"vault_write_text_versioned",
			{
				path: readerNotesPath(paperPath),
				content,
				expectedVersion,
			},
		);
		return { status: "saved", version: result?.version ?? null };
	} catch (error) {
		if (errorCode(error) === "vault_write_conflict")
			return { status: "conflict" };
		throw error;
	}
}

/**
 * "Overwrite" after a conflict: take the computer's current version and save
 * against it. Still versioned, so a third edit landing in between conflicts
 * again rather than being lost.
 */
export async function overwriteReaderNotes(
	paperPath: string,
	content: string,
): Promise<SaveNotesResult> {
	const current = await readReaderNotes(paperPath);
	return saveReaderNotes(paperPath, content, current.version);
}

function isMissingFile(error: unknown): boolean {
	const code = errorCode(error) ?? "";
	if (/not_found|notfound/i.test(code)) return true;
	const text = error instanceof Error ? error.message : String(error);
	return /not found|no such file|cannot find|os error 2\b/i.test(text);
}
