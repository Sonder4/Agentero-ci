/**
 * Group ids for the workspace's resizable panel group.
 *
 * The workspace group does not always hold the same panels: the Vault rail
 * exists only with an open Vault, and on the tablet both rails move into
 * drawers when the screen is portrait or narrow (rotation, split screen,
 * window resize).
 *
 * react-resizable-panels 4.12.2 stores layouts in a module-level Map keyed by
 * the group object (dist :449), but reads it with a linear search by group id
 * that returns the first match (:454-465). Unmounting or re-registering a
 * group removes its entry (:451, :1515). The throw (`Invalid 1 panel layout:
 * 0%, 100%, 0%`, :845-848) comes from a layout whose entry count differs from
 * the group's panel constraints. A changed panel set under the same id is
 * therefore only a problem while the old registration is still there: an
 * imperative resize / collapse before the effect re-registers the group, the
 * ResizeObserver callback (:1451), or a StrictMode / ErrorBoundary remount
 * where the old and new instances briefly coexist, can all read the old
 * three-panel data back by id for the new one-panel group (or the reverse).
 *
 * Giving every panel set its own id, and never reusing an id after the set
 * changed, means a lookup by id can only find this panel set's own entry. The
 * group re-registers under the new id without remounting its children, and
 * starts from the panels' default sizes (or the layout it last had for that
 * same panel set), which is always a legal layout for the panels it holds.
 *
 * The library also writes the id into `data-testid`. It changes at runtime,
 * so e2e tests and `agentero ui` selectors must not depend on it; select the
 * group with `[data-group]` instead (as use-android-tablet-window.ts does).
 */

export type WorkspacePanelSet = {
	/** A Vault is open, so the left rail can be a panel. */
	hasVault: boolean;
	/** Tablet portrait / narrow: both rails are drawers, not panels. */
	drawers: boolean;
};

/** Panel ids mounted in the workspace group, in on-screen order. */
export function workspacePanelIds({
	hasVault,
	drawers,
}: WorkspacePanelSet): string[] {
	const ids: string[] = [];
	if (hasVault && !drawers) ids.push("sidebar");
	ids.push("source");
	if (!drawers) ids.push("right-sidebar");
	return ids;
}

/**
 * The panel library's "layout does not match the panels" throw. A remount
 * re-registers the group from its panels' own default sizes, so the shell
 * retries it once instead of showing the error card (safety net only; the
 * group id above is what keeps it from happening).
 */
export function isPanelLayoutMismatchError(error: Error): boolean {
	return /^Invalid \d+ panel layout:/.test(error.message);
}

/** Shared by every source so two mounted shells never share an id either. */
let generation = 0;

/**
 * Returns a function that maps the current panel ids to a group id. The id
 * stays the same while the panel set is unchanged and gets a fresh, never
 * reused suffix whenever it changes, including when it changes back.
 */
export function createPanelGroupIdSource(
	prefix: string,
): (panelIds: readonly string[]) => string {
	let signature: string | null = null;
	let current = "";
	return (panelIds) => {
		const next = panelIds.join(",");
		if (next !== signature) {
			signature = next;
			generation += 1;
			current = `${prefix}-${generation}-${panelIds.length}`;
		}
		return current;
	};
}
