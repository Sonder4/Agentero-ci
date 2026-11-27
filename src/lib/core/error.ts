/**
 * Coerce unknown thrown values into a display string.
 *
 * Tauri plugin and IPC failures often reject with a plain object rather than
 * an `Error`; `String()` turned those into "[object Object]" in toasts. Use
 * the object's `message` when it has one, otherwise its JSON.
 */
export function errorText(error: unknown): string {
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
