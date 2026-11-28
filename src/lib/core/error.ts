/**
 * Unicode format characters (category Cf) are invisible but change how text
 * is laid out: bidi overrides and isolates (U+202A–202E, U+2066–2069) can
 * make an error read backwards or disguise a file name, and zero-width
 * characters hide inside words. Display text drops them. Two uses that real
 * text needs survive: a zero-width joiner between emoji (family, profession
 * and flag sequences) and the tag characters of a subdivision flag. Line
 * breaks and other control characters (category Cc) are left alone.
 */
const FORMAT_CHARS =
	/(\p{Extended_Pictographic}(?:\p{Emoji_Modifier}|\uFE0F)?\u200D(?=\p{Extended_Pictographic}))|(\u{1F3F4}[\u{E0020}-\u{E007E}]+\u{E007F})|\p{Cf}/gu;

/** `text` without Unicode format characters, for showing to the user. */
export function stripFormatChars(text: string): string {
	return text.replace(
		FORMAT_CHARS,
		(_match, joined?: string, flag?: string) => joined ?? flag ?? "",
	);
}

/**
 * Coerce unknown thrown values into a display string.
 *
 * Tauri plugin and IPC failures often reject with a plain object rather than
 * an `Error`; `String()` turned those into "[object Object]" in toasts. Use
 * the object's `message` when it has one, otherwise its JSON. Unicode format
 * characters are removed (see `stripFormatChars`).
 */
export function errorText(error: unknown): string {
	return stripFormatChars(rawErrorText(error));
}

function rawErrorText(error: unknown): string {
	if (error instanceof Error) return error.message;
	if (typeof error === "string") return error;
	if (error && typeof error === "object") {
		const message = (error as { message?: unknown }).message;
		if (typeof message === "string" && message.trim()) return message;
		try {
			const json = JSON.stringify(error);
			if (json && json !== "{}") return json;
		} catch {
			// Circular or otherwise unserializable: fall through.
		}
		// Still better than "[object Object]": an error code, else the type.
		const code = errorCode(error);
		if (code) return code;
		const name = (error as { constructor?: { name?: unknown } }).constructor
			?.name;
		if (typeof name === "string" && name) return name;
	}
	return String(error);
}

export function errorCode(error: unknown): string | undefined {
	return error &&
		typeof error === "object" &&
		"code" in error &&
		typeof error.code === "string"
		? error.code
		: undefined;
}
