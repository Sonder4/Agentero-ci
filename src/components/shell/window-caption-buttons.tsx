/**
 * Caption buttons for the frameless Windows and Linux workspace windows.
 */

import { Copy, Minus, Square, X } from "lucide-react";
import { createContext, useContext, useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { onboardingStore } from "@/components/onboarding/onboarding-store";
import { errorText } from "@/lib/core/error";
import { logger } from "@/lib/core/logger";
import { notifyError } from "@/lib/core/notify";
import { getPlatformOS, isMobileApp, isTauri } from "@/lib/core/tauri";
import { cn } from "@/lib/core/utils";

const platform = getPlatformOS();
export const hasWindowCaption =
	isTauri() &&
	!isMobileApp() &&
	(platform === "windows" || platform === "linux");

/** True when the right rail header owns the caption buttons. */
export const WindowCaptionInRailContext = createContext(false);

export function useWindowCaptionInRail(): boolean {
	return useContext(WindowCaptionInRailContext);
}

type CaptionAction = "minimize" | "toggleMaximize" | "close" | "startDragging";

async function runCaptionAction(action: CaptionAction): Promise<void> {
	try {
		const { getCurrentWindow } = await import("@tauri-apps/api/window");
		await getCurrentWindow()[action]();
	} catch (error) {
		logger.warn("window caption action failed", {
			action,
			error: errorText(error),
		});
		notifyError(errorText(error));
	}
}

const CAPTION_BUTTON =
	"inline-flex w-[2.875rem] shrink-0 items-center justify-center text-muted-foreground transition-colors duration-100 outline-none hover:bg-foreground/10 hover:text-foreground focus-visible:bg-foreground/10 focus-visible:text-foreground active:bg-foreground/15 motion-reduce:transition-none";

export function WindowCaptionButtons({ className }: { className?: string }) {
	const { t } = useTranslation("app");
	const onboarding = useStore(onboardingStore, (state) => state.open);
	const [maximized, setMaximized] = useState(false);

	useEffect(() => {
		let disposed = false;
		let unlisten: (() => void) | undefined;
		void (async () => {
			const { getCurrentWindow } = await import("@tauri-apps/api/window");
			const win = getCurrentWindow();
			const sync = async () => {
				const next = await win.isMaximized();
				if (!disposed) setMaximized(next);
			};
			await sync();
			const off = await win.onResized(() => {
				void sync();
			});
			if (disposed) off();
			else unlisten = off;
		})().catch((error) => {
			logger.warn("window caption state failed", { error: errorText(error) });
		});
		return () => {
			disposed = true;
			unlisten?.();
		};
	}, []);

	const maximizeLabel = maximized
		? t("titlebar.windowRestore")
		: t("titlebar.windowMaximize");
	const buttons = (
		<div
			data-window-caption
			className={cn("flex shrink-0 items-stretch self-stretch", className)}
		>
			<button
				type="button"
				aria-label={t("titlebar.windowMinimize")}
				title={t("titlebar.windowMinimize")}
				data-ui-action="window.caption.minimize"
				className={CAPTION_BUTTON}
				onClick={() => void runCaptionAction("minimize")}
			>
				<Minus className="size-3.5" strokeWidth={1.5} aria-hidden />
			</button>
			<button
				type="button"
				aria-label={maximizeLabel}
				title={maximizeLabel}
				data-ui-action="window.caption.maximize"
				className={CAPTION_BUTTON}
				onClick={() => void runCaptionAction("toggleMaximize")}
			>
				{maximized ? (
					<Copy className="size-3 -scale-x-100" strokeWidth={1.5} aria-hidden />
				) : (
					<Square className="size-3" strokeWidth={1.5} aria-hidden />
				)}
			</button>
			<button
				type="button"
				aria-label={t("titlebar.windowClose")}
				title={t("titlebar.windowClose")}
				data-ui-action="window.caption.close"
				className={cn(
					CAPTION_BUTTON,
					"hover:bg-destructive hover:text-white focus-visible:bg-destructive focus-visible:text-white active:bg-destructive/85",
				)}
				onClick={() => void runCaptionAction("close")}
			>
				<X className="size-4" strokeWidth={1.5} aria-hidden />
			</button>
		</div>
	);
	// The setup overlay covers the workspace. Move the existing controls above
	// it so the window stays movable and each action still has one owner.
	if (!onboarding) return buttons;
	return createPortal(
		<div className="fixed inset-x-0 top-0 z-50 flex h-8">
			<div className="flex-1" data-tauri-drag-region />
			{buttons}
		</div>,
		document.body,
	);
}

/**
 * Empty Dockview header space along the window's top edge acts like a title
 * bar: drag moves the window, double-click toggles maximize. Lower split
 * groups keep Dockview's own group drag.
 */
export function useTopEdgeWindowDrag(enabled: boolean): void {
	useEffect(() => {
		if (!enabled) return;
		const onMouseDown = (event: MouseEvent) => {
			const target = event.target;
			if (
				event.button !== 0 ||
				(event.detail !== 1 && event.detail !== 2) ||
				!(target instanceof HTMLElement) ||
				!target.classList.contains("dv-void-container") ||
				target.getBoundingClientRect().top > 1
			)
				return;
			event.preventDefault();
			void runCaptionAction(
				event.detail === 2 ? "toggleMaximize" : "startDragging",
			);
		};
		document.addEventListener("mousedown", onMouseDown);
		return () => document.removeEventListener("mousedown", onMouseDown);
	}, [enabled]);
}
