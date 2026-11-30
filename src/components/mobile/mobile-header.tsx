import type { ReactNode } from "react";

/**
 * Phone pane header in the desktop shell's language: one compact row on the
 * sidebar surface (like the desktop rail / Dock header), small ghost icon
 * buttons, 14px text. Slightly taller than the desktop 36px row so every
 * control keeps a comfortable touch target.
 *
 * The native shell already pads the WebView below the status bar and above
 * the gesture bar, so this sits in normal flow — no `fixed` positioning and
 * no safe-area math here.
 */
export function MobileHeader({
	leading,
	children,
	trailing,
}: {
	leading?: ReactNode;
	children?: ReactNode;
	trailing?: ReactNode;
}) {
	return (
		<header className="flex h-12 shrink-0 select-none items-center gap-1.5 border-b bg-sidebar px-2 text-sm leading-none md:h-11 md:px-3">
			{leading}
			<div className="flex h-full min-w-0 flex-1 items-center gap-2">
				{children}
			</div>
			{trailing ? (
				<div className="flex h-full shrink-0 items-center gap-1">
					{trailing}
				</div>
			) : null}
		</header>
	);
}
