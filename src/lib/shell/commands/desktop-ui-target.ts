/**
 * CLI script errors: keep new codes in docs/backend/cli.md and the
 * ACTION_ERROR_CODES list in cli/src/commands/ui.rs.
 */
export class UiActionError extends Error {
	readonly code: string;
	constructor(code: string, message: string) {
		super(message);
		this.code = code;
	}
}

export function fail(code: string, message: string): never {
	throw new UiActionError(code, message);
}

type ControlTarget = { id?: string; label: string };

/** An action id takes precedence over an exact accessible label. */
export function matchControls<T extends ControlTarget>(
	controls: readonly T[],
	target: string,
) {
	const byId = controls.filter((control) => control.id === target);
	return byId.length
		? byId
		: controls.filter((control) => control.label === target);
}

/** Select before scrolling: ambiguous names must not move an arbitrary container. */
export function selectControl<T extends ControlTarget>(
	controls: readonly T[],
	target: string,
	occurrence?: number,
): T {
	const matches = matchControls(controls, target);
	if (!matches.length)
		fail("control_not_found", `No rendered control matches "${target}".`);
	if (matches.length > 1 && occurrence == null)
		fail(
			"control_ambiguous",
			`${matches.length} controls match "${target}". Choose --occurrence or a unique action id.`,
		);
	const control = matches[(occurrence ?? 1) - 1];
	if (!control || (occurrence != null && !Number.isInteger(occurrence)))
		fail(
			"occurrence_out_of_range",
			`Only ${matches.length} control(s) match "${target}".`,
		);
	return control;
}
