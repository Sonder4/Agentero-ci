/**
 * Global user-facing notifications (top-right toasts via Sonner).
 *
 * Use for operational failures across vault / lookup / tree / library.
 * Keep form-field validation (inline under the input) local to the form.
 */

import { createElement } from "react";
import { type ExternalToast, toast } from "sonner";
import { BACKGROUND_TASK_CANCELLED_MESSAGE } from "@/lib/core/background-tasks";
import { errorText, stripFormatChars } from "@/lib/core/error";
import { reportNotificationError } from "@/lib/core/logger";

export type NotifyOptions = {
	/** Optional secondary line under the title. */
	description?: string;
	/** Diagnostic context when the caller knows the underlying operation. */
	diagnostic?: { operation?: string; code?: string; session?: string };
	/** Stable id collapses duplicates (same id replaces the previous toast). */
	id?: string | number;
	/** Auto-dismiss ms; default 7s for errors. */
	duration?: number;
	/**
	 * Optional inline action (e.g. "Open settings" on a config error).
	 * `uiAction` tags the button with `data-ui-action` for `agentero ui`.
	 */
	action?: { label: string; onClick: () => void; uiAction?: string };
};

type ToastAction = { label: string; onClick: () => void; uiAction?: string };

/**
 * Sonner renders an `Action` object as its own button, which cannot carry
 * extra attributes. A tagged action becomes a button with the same Sonner
 * hooks (`data-button` / `data-action`) plus `data-ui-action`, and dismisses
 * the toast on click like the built-in one.
 */
function toastAction(
	action: ToastAction | undefined,
	dismiss: () => void,
): ExternalToast["action"] {
	if (!action?.uiAction) return action;
	return createElement(
		"button",
		{
			type: "button",
			"data-button": "",
			"data-action": "",
			"data-ui-action": action.uiAction,
			onClick: () => {
				action.onClick();
				dismiss();
			},
		},
		action.label,
	);
}

/** Longest text a toast shows; the full text still goes to the log. */
export const TOAST_TEXT_MAX = 300;

/**
 * Shorten `text` for a toast, marking the cut with an ellipsis. Unicode
 * format characters (bidi overrides, zero-width characters) are removed
 * first, so they neither disguise the text nor count toward the limit.
 */
export function toastText(text: string): string;
export function toastText(text: string | undefined): string | undefined;
export function toastText(text: string | undefined): string | undefined {
	if (text === undefined) return text;
	const shown = stripFormatChars(text);
	if (shown.length <= TOAST_TEXT_MAX) return shown;
	return `${shown.slice(0, TOAST_TEXT_MAX - 1)}…`;
}

/** Toast text that is not cut: only the format characters go. */
function plainToastText(text: string | undefined): string | undefined {
	return text === undefined ? text : stripFormatChars(text);
}

/** Show an error toast in the top-right stack. */
export function notifyError(
	message: string,
	opts: NotifyOptions = {},
): string | number {
	// Callers sometimes pass a caught value straight through; never render
	// "[object Object]" for a plain error object.
	const text = (
		typeof message === "string" ? message : errorText(message as unknown)
	)?.trim();
	if (!text) return "";
	// User-initiated cancel is not an error — do not toast.
	if (text === BACKGROUND_TASK_CANCELLED_MESSAGE) return "";
	reportNotificationError(
		opts.description ? `${text}\n${opts.description}` : text,
		opts.diagnostic,
	);
	reportNetworkFailureIfLikely(text, opts.description);
	let id: string | number | undefined = opts.id;
	// The log above keeps the full text; a toast only needs the gist.
	id = toast.error(toastText(text), {
		description: toastText(opts.description),
		id: opts.id,
		// Keep the action reachable much longer than a plain error toast, so the
		// user has time to click through to the settings fix.
		duration: opts.duration ?? (opts.action ? 20_000 : 7000),
		action: toastAction(opts.action, () => {
			if (id !== undefined) toast.dismiss(id);
		}),
	});
	return id;
}

/** Warning / soft failure (e.g. import partial success with warnings). */
export function notifyWarning(
	message: string,
	opts: NotifyOptions = {},
): string | number {
	const text = message?.trim();
	if (!text) return "";
	reportNetworkFailureIfLikely(text, opts.description);
	let id: string | number | undefined = opts.id;
	id = toast.warning(toastText(text), {
		description: toastText(opts.description),
		id: opts.id,
		duration: opts.duration ?? (opts.action ? 20_000 : 6000),
		action: toastAction(opts.action, () => {
			if (id !== undefined) toast.dismiss(id);
		}),
	});
	return id;
}

/** Neutral information: nothing failed, but the user should know. */
export function notifyInfo(
	message: string,
	opts: NotifyOptions = {},
): string | number {
	const text = message?.trim();
	if (!text) return "";
	let id: string | number | undefined = opts.id;
	id = toast.info(toastText(text), {
		description: toastText(opts.description),
		id: opts.id,
		duration: opts.duration ?? 5000,
		action: toastAction(opts.action, () => {
			if (id !== undefined) toast.dismiss(id);
		}),
	});
	return id;
}

/** Brief success feedback (optional; keep rare per UI simplicity rules). */
export function notifySuccess(
	message: string,
	opts: NotifyOptions = {},
): string | number {
	const text = message?.trim();
	if (!text) return "";
	return toast.success(plainToastText(text), {
		description: plainToastText(opts.description),
		id: opts.id,
		duration: opts.duration ?? 3500,
	});
}

export type UndoOptions = {
	actionLabel: string;
	onAction: () => void;
	/** Auto-dismiss ms; default 8s so the action stays reachable. */
	duration?: number;
};

/** Neutral toast with an inline action (e.g. "Deleted N · Undo"). */
export function notifyUndo(
	message: string,
	{ actionLabel, onAction, duration }: UndoOptions,
): string | number {
	const text = message?.trim();
	if (!text) return "";
	return toast(plainToastText(text), {
		duration: duration ?? 8000,
		action: { label: actionLabel, onClick: onAction },
	});
}

export type ActionOptions = NotifyOptions & {
	actionLabel: string;
	onAction: () => void;
};

/** Neutral notice with an explicit action, for non-destructive workflows. */
export function notifyAction(
	message: string,
	{ actionLabel, onAction, description, id, duration }: ActionOptions,
): string | number {
	const text = message?.trim();
	if (!text) return "";
	return toast(plainToastText(text), {
		description: plainToastText(description),
		id,
		duration: duration ?? 12_000,
		action: { label: actionLabel, onClick: onAction },
	});
}

/**
 * Primary action (e.g. "Open settings"). Both or neither: omit both where
 * this device has nowhere to go (the phone has no settings screen), and
 * the reminder is text only. A label without a handler (or the reverse)
 * would be dropped silently, so the type does not allow it. The type does
 * not catch an empty label, though: the runtime checks truthiness, so
 * actionLabel "" (or dismissLabel "") still drops that button silently.
 */
type ReminderAction =
	| { actionLabel: string; onAction: () => void }
	| { actionLabel?: never; onAction?: never };

/**
 * Optional secondary action (e.g. "Don't remind again"). Both or neither:
 * omit both for a single-action reminder; the toast can still be closed.
 */
type ReminderDismiss =
	| { dismissLabel: string; onDismiss: () => void }
	| { dismissLabel?: never; onDismiss?: never };

export type ReminderOptions = {
	description?: string;
	/** Stable id collapses duplicates (same id replaces the previous toast). */
	id?: string | number;
	/** Auto-dismiss ms; default 20s so both buttons stay reachable. */
	duration?: number;
} & ReminderAction &
	ReminderDismiss;

/**
 * Periodic config reminder with up to two choices: jump to the fix, and
 * optionally stop showing it. Uses Sonner's secondary `cancel` button so
 * "don't remind again" does not read as the primary call to action. Callers
 * that already surface a persistent in-place control (the Markdown conflict
 * banner) omit the secondary label: a dismiss that does nothing is worse than
 * no dismiss at all.
 */
export function notifyReminder(
	message: string,
	{
		description,
		id,
		duration,
		actionLabel,
		onAction,
		dismissLabel,
		onDismiss,
	}: ReminderOptions,
): string | number {
	const text = message?.trim();
	if (!text) return "";
	// Both halves are optional so a caller with an in-place control can drop the
	// no-op secondary action; pass the pair only when both are present.
	const cancel =
		dismissLabel && onDismiss
			? { label: dismissLabel, onClick: onDismiss }
			: undefined;
	return toast(plainToastText(text), {
		description: plainToastText(description),
		id,
		duration: duration ?? 20_000,
		action:
			actionLabel && onAction
				? { label: actionLabel, onClick: onAction }
				: undefined,
		cancel,
		// Stack the actions below the text instead of Sonner's default inline row
		// (see `cn-reminder-toast` in index.css).
		classNames: { toast: "cn-reminder-toast" },
	});
}

/**
 * Network-ish failure text (Host errors are English; UI messages pass through).
 * Kept narrow so the proxy reminder only fires on real connectivity failures.
 */
const NETWORK_FAILURE_RE =
	/timed?\s*out|timeout|dns|name resolution|resolve host|connection (refused|reset|closed|aborted)|connect(ion)? (error|failed)|network (is )?unreachable|failed to (connect|fetch|resolve)|unreachable|\btls\b|handshake|certificate|\bproxy\b/i;

export function isLikelyNetworkFailure(message: string): boolean {
	return NETWORK_FAILURE_RE.test(message);
}

/**
 * Registered by the main window (`useConfigReminders`) to surface the proxy
 * reminder. Kept as a setter so this funnel stays a leaf: the reminder module
 * imports this file, and importing it back would create a cycle.
 */
let networkFailureReporter: (() => void) | null = null;

export function setNetworkFailureReporter(fn: (() => void) | null): void {
	networkFailureReporter = fn;
}

function reportNetworkFailureIfLikely(
	message: string,
	description?: string,
): void {
	if (!isLikelyNetworkFailure(`${message} ${description ?? ""}`)) return;
	// Registered by the main window (see `use-config-reminders`).
	networkFailureReporter?.();
}

/** Coerce unknown catch values into a display string. */
export function errorMessage(err: unknown, fallback = "Error"): string {
	return stripFormatChars(rawErrorMessage(err, fallback));
}

function rawErrorMessage(err: unknown, fallback: string): string {
	if (err instanceof Error && err.message.trim()) return err.message;
	if (typeof err === "string" && err.trim()) return err;
	if (err != null && String(err).trim()) return String(err);
	return fallback;
}
