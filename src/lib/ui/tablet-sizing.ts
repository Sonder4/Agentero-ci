/**
 * Tablet sizing contract. The CSS tokens live in
 * `src/tablet-ui.css` under `:root[data-tablet-ui]`; this module holds the
 * numbers code needs (virtualizer row height, editor default) and the audit
 * that checks a rendered surface against the contract.
 *
 * All values are CSS px, which equal Android dp inside the WebView.
 */

export const TABLET_UI_ATTRIBUTE = "data-tablet-ui";

export const TABLET_SIZING = {
	minFontPx: 10.2,
	minHitPx: 44,
	/** Icon-only controls have a wider touch area than their visible bounds. */
	minIconHitWidthPx: 44,
	minIconHitHeightPx: 48,
	minHitGapPx: 4,
} as const;

/** File tree row height on tablets; must match `--tablet-row-h`. */
export const TABLET_TREE_ROW_PX = 44;

/** Desktop default `editorFontSize`. */
const DESKTOP_EDITOR_DEFAULT_PX = 14;
/** Body rung of the tablet scale (15–16). */
export const TABLET_EDITOR_DEFAULT_PX = 16;

/**
 * Markdown body size on tablets. The untouched desktop default is lifted to
 * the tablet body rung; any other stored value is the user's choice and wins.
 */
export function tabletEditorFontSize(stored: number, tablet: boolean): number {
	if (!tablet) return stored;
	return stored === DESKTOP_EDITOR_DEFAULT_PX
		? TABLET_EDITOR_DEFAULT_PX
		: stored;
}

/** Mark the document so the tablet tokens apply, including portaled overlays. */
export function applyTabletUi(
	enabled: boolean,
	root = document.documentElement,
): void {
	if (enabled) root.setAttribute(TABLET_UI_ATTRIBUTE, "");
	else root.removeAttribute(TABLET_UI_ATTRIBUTE);
}

// --- Audit -------------------------------------------------------------------

export type TabletSizingViolation = {
	kind: "font" | "hit" | "spacing";
	target: string;
	detail: string;
};

export type Box = { left: number; top: number; right: number; bottom: number };

export type TabletAuditMeasure = {
	/** Visual border box. */
	rect: (el: Element) => Box;
	/** Touch box: the visual box grown by an absolutely positioned `::after`. */
	hitBox: (el: Element) => Box;
	fontSizePx: (el: Element) => number;
	visible: (el: Element) => boolean;
};

const INTERACTIVE_SELECTOR = [
	"button",
	"a[href]",
	'[role="button"]',
	'[role="tab"]',
	'[role="menuitem"]',
	'[role="menuitemradio"]',
	'[role="menuitemcheckbox"]',
	'[role="option"]',
	'[role="switch"]',
	'[role="checkbox"]',
	'[role="radio"]',
	'input:not([type="hidden"])',
	"select",
	"textarea",
].join(",");

/** Rows that are contiguous by design: list, menu and segmented items. */
const ROW_ROLES = new Set([
	"tab",
	"menuitem",
	"menuitemradio",
	"menuitemcheckbox",
	"option",
	"treeitem",
	"radio",
]);

const SKIP_SELECTOR =
	"[data-tablet-audit-skip], [contenteditable='true'], [aria-hidden='true']";

function px(value: string): number {
	const n = Number.parseFloat(value);
	return Number.isFinite(n) ? n : 0;
}

export const domMeasure: TabletAuditMeasure = {
	rect(el) {
		const r = el.getBoundingClientRect();
		return { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
	},
	hitBox(el) {
		const box = domMeasure.rect(el);
		const after = getComputedStyle(el, "::after");
		if (
			after.position !== "absolute" ||
			after.content === "none" ||
			after.content === "normal"
		) {
			return box;
		}
		const grow = (v: string) => (v === "auto" ? 0 : Math.max(0, -px(v)));
		return {
			left: box.left - grow(after.left),
			top: box.top - grow(after.top),
			right: box.right + grow(after.right),
			bottom: box.bottom + grow(after.bottom),
		};
	},
	fontSizePx(el) {
		return px(getComputedStyle(el).fontSize);
	},
	visible(el) {
		const r = el.getBoundingClientRect();
		if (r.width <= 1 || r.height <= 1) return false;
		const style = getComputedStyle(el);
		return style.visibility !== "hidden" && style.display !== "none";
	},
};

function describe(el: Element): string {
	const label =
		el.getAttribute("aria-label") ??
		el.getAttribute("data-ui-action") ??
		el.getAttribute("data-slot") ??
		(el.textContent ?? "").trim().slice(0, 32);
	return `${el.tagName.toLowerCase()}${label ? ` "${label}"` : ""}`;
}

function isIconOnly(el: Element): boolean {
	return (
		(el.textContent ?? "").trim() === "" && el.querySelector("svg") !== null
	);
}

function gap(a: Box, b: Box): number {
	const dx = Math.max(b.left - a.right, a.left - b.right);
	const dy = Math.max(b.top - a.bottom, a.top - b.bottom);
	// Boxes that share neither a row nor a column are not neighbours.
	if (dx > 0 && dy > 0) return Number.POSITIVE_INFINITY;
	return Math.max(dx, dy);
}

function contiguousByDesign(a: Element, b: Element): boolean {
	if (a.contains(b) || b.contains(a)) return true;
	const roleA = a.getAttribute("role") ?? "";
	const roleB = b.getAttribute("role") ?? "";
	if (ROW_ROLES.has(roleA) && roleA === roleB) return true;
	// File tree rows carry their path; they stack edge to edge like list rows.
	if (a.hasAttribute("data-path") && b.hasAttribute("data-path")) return true;
	return false;
}

/** Check a rendered surface. Pass a fake `measure` in tests without layout. */
export function auditTabletSizing(
	root: ParentNode = document,
	measure: TabletAuditMeasure = domMeasure,
): TabletSizingViolation[] {
	const violations: TabletSizingViolation[] = [];
	const skip = (el: Element) => el.closest(SKIP_SELECTOR) !== null;

	const textHosts = new Set<Element>();
	const walker = (
		root instanceof Document ? root : ((root as Node).ownerDocument ?? document)
	).createTreeWalker(root as Node, NodeFilter.SHOW_TEXT);
	for (let node = walker.nextNode(); node; node = walker.nextNode()) {
		if ((node.textContent ?? "").trim() === "") continue;
		const parent = node.parentElement;
		if (parent && !skip(parent)) textHosts.add(parent);
	}
	for (const el of textHosts) {
		if (!measure.visible(el)) continue;
		const size = measure.fontSizePx(el);
		if (size > 0 && size + 0.01 < TABLET_SIZING.minFontPx) {
			violations.push({
				kind: "font",
				target: describe(el),
				detail: `font-size ${size}px < ${TABLET_SIZING.minFontPx}px`,
			});
		}
	}

	const targets = Array.from(
		root.querySelectorAll(INTERACTIVE_SELECTOR),
	).filter((el) => !skip(el) && measure.visible(el));
	const boxes = targets.map((el) => measure.hitBox(el));
	targets.forEach((el, i) => {
		const box = boxes[i];
		const w = box.right - box.left;
		const h = box.bottom - box.top;
		const icon = isIconOnly(el);
		const minW = icon
			? TABLET_SIZING.minIconHitWidthPx
			: TABLET_SIZING.minHitPx;
		const minH = icon
			? TABLET_SIZING.minIconHitHeightPx
			: TABLET_SIZING.minHitPx;
		if (w + 0.5 < minW || h + 0.5 < minH) {
			violations.push({
				kind: "hit",
				target: describe(el),
				detail: `hit ${Math.round(w)}×${Math.round(h)} < ${minW}×${minH}${icon ? " (icon)" : ""}`,
			});
		}
	});
	for (let i = 0; i < targets.length; i++) {
		for (let j = i + 1; j < targets.length; j++) {
			if (contiguousByDesign(targets[i], targets[j])) continue;
			const d = gap(boxes[i], boxes[j]);
			if (d + 0.5 < TABLET_SIZING.minHitGapPx) {
				violations.push({
					kind: "spacing",
					target: `${describe(targets[i])} ↔ ${describe(targets[j])}`,
					detail:
						d < 0
							? `hit areas overlap by ${Math.round(-d)}px`
							: `hit gap ${Math.round(d)}px < 4px`,
				});
			}
		}
	}
	return violations;
}

type AuditWindow = Window & {
	agenteroTabletAudit?: () => TabletSizingViolation[];
};

/**
 * Dev entry for the live audit on a device or AVD: run
 * `agenteroTabletAudit()` in the WebView console (chrome://inspect) at
 * 1422×949 or 949×1422 to list violations with real layout.
 */
export function installTabletAuditHook(target: Window = window): void {
	(target as AuditWindow).agenteroTabletAudit = () => {
		const violations = auditTabletSizing(target.document);
		if (violations.length > 0) console.table(violations);
		return violations;
	};
}
