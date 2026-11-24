/**
 * CLI script errors: keep new codes in docs/backend/cli.md and the
 * ACTION_ERROR_CODES list in cli/src/commands/ui.rs.
 */
export class UiActionError extends Error {
	readonly code: string;
	/** Extra JSON for `error.details`, e.g. the controls an assertion saw. */
	readonly details?: Record<string, unknown>;
	constructor(
		code: string,
		message: string,
		details?: Record<string, unknown>,
	) {
		super(message);
		this.code = code;
		this.details = details;
	}
}

export function fail(
	code: string,
	message: string,
	details?: Record<string, unknown>,
): never {
	throw new UiActionError(code, message, details);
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

/** One control as scripts see it; shared by wait, assert, and later fill / select. */
export type ControlSnapshot = {
	id?: string;
	label: string;
	role: string;
	state?: Record<string, string | number | boolean>;
	disabled?: boolean;
	visible?: boolean;
};

/** `--state k=v`, `--text`, `--in-viewport`, `--count`, `--gone`, `--occurrence`. */
export type JudgeSpec = {
	state?: Record<string, string>;
	text?: string;
	visible?: boolean;
	count?: number;
	gone?: boolean;
	occurrence?: number;
};

/** Keys that read as `false` when a control does not report them. */
const BOOLEAN_STATE_KEYS = new Set([
	"checked",
	"selected",
	"expanded",
	"pressed",
	"focused",
	"disabled",
]);

/** A state value as the CLI compares it: `true` / `false`, numbers, text. */
export function stateText(snapshot: ControlSnapshot, key: string): string {
	if (key === "disabled") return String(Boolean(snapshot.disabled));
	const value = snapshot.state?.[key];
	if (value === undefined) return BOOLEAN_STATE_KEYS.has(key) ? "false" : "";
	return String(value);
}

/** True when the snapshot satisfies every state, text and viewport predicate. */
export function matchesState(
	snapshot: ControlSnapshot,
	spec: JudgeSpec,
): boolean {
	for (const [key, expected] of Object.entries(spec.state ?? {}))
		if (stateText(snapshot, key) !== expected) return false;
	if (spec.text != null) {
		const text = spec.text;
		const value = snapshot.state?.value;
		const haystacks = [snapshot.label, typeof value === "string" ? value : ""];
		if (!haystacks.some((haystack) => haystack.includes(text))) return false;
	}
	return !spec.visible || Boolean(snapshot.visible);
}

/** `--count N` is exact, `--gone` means none, otherwise at least one. */
export function countSatisfied(matched: number, spec: JudgeSpec): boolean {
	if (spec.gone) return matched === 0;
	if (spec.count != null) return matched === spec.count;
	return matched > 0;
}

/** Whether a wait needs predicate judging rather than plain presence. */
export function hasPredicates(spec: JudgeSpec): boolean {
	return Boolean(
		Object.keys(spec.state ?? {}).length ||
			spec.text != null ||
			spec.visible ||
			spec.count != null ||
			spec.occurrence != null,
	);
}

/** Judge snapshots matching a target; `candidates` is what an error reports. */
export function judgeControls(
	snapshots: readonly ControlSnapshot[],
	spec: JudgeSpec,
) {
	const candidates =
		spec.occurrence == null
			? [...snapshots]
			: snapshots.slice(spec.occurrence - 1, spec.occurrence);
	const matched = candidates.filter((snapshot) => matchesState(snapshot, spec));
	return {
		pass: countSatisfied(matched.length, spec),
		matched,
		candidates,
	};
}
