import {
	ArrowLeft,
	ArrowRight,
	ExternalLink,
	Globe,
	Plus,
	RotateCw,
	X,
} from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { useTranslation } from "react-i18next";
import { SidebarBrowserAnnotations } from "@/components/shell/sidebar-browser-annotations";
import { SidebarBrowserCookies } from "@/components/shell/sidebar-browser-cookies";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Input } from "@/components/ui/input";
import { useAnyModalOverlayOpen } from "@/hooks/use-overlay-registration";
import {
	commands,
	type SidebarBrowserCommand,
	type SidebarBrowserState,
} from "@/lib/core/bindings";
import { errorText } from "@/lib/core/error";
import { notifyError } from "@/lib/core/notify";
import { openExternalUrl } from "@/lib/core/open-external";
import {
	NATIVE_WEBVIEW_OVERLAY_SELECTOR,
	sidebarBrowserUrl,
	supportsSidebarBrowser,
} from "@/lib/web-view/sidebar-browser-url";
import { DOCKVIEW_DRAGGING_CLASS } from "@/lib/workspace/dockview-drag-selection";
import { createViewId } from "@/lib/workspace/tabs/model";

async function browserCommand(viewId: string, command: SidebarBrowserCommand) {
	const result = await commands.sidebarBrowserCommand(viewId, command);
	if (result.status === "error") throw new Error(result.error);
	return result.data;
}

function samePage(
	previous: SidebarBrowserState | null,
	next: SidebarBrowserState,
) {
	return (
		previous?.url === next.url &&
		previous.title === next.title &&
		previous.loading === next.loading &&
		previous.canGoBack === next.canGoBack &&
		previous.canGoForward === next.canGoForward
	);
}

function boundsFor(element: HTMLElement) {
	const { left, top, right, bottom } = element.getBoundingClientRect();
	const x = Math.ceil(Math.max(0, left));
	const y = Math.ceil(Math.max(0, top));
	const width = Math.floor(Math.min(window.innerWidth, right)) - x;
	const height = Math.floor(Math.min(window.innerHeight, bottom)) - y;
	return width > 0 && height > 0 ? { x, y, width, height } : null;
}

export function SidebarBrowserPanel({ visible }: { visible: boolean }) {
	const { t } = useTranslation("app");
	const [activeId, setActiveId] = useState(createViewId);
	const [tabs, setTabs] = useState<{ id: string; title: string }[]>(() => [
		{ id: activeId, title: "" },
	]);
	const setTitle = useCallback((id: string, title: string) => {
		setTabs((current) =>
			current.map((tab) =>
				tab.id === id && tab.title !== title ? { id, title } : tab,
			),
		);
	}, []);
	const addTab = () => {
		const id = createViewId();
		setTabs((current) => [...current, { id, title: "" }]);
		setActiveId(id);
	};
	const closeTab = () => {
		const index = tabs.findIndex((tab) => tab.id === activeId);
		const remaining = tabs.filter((tab) => tab.id !== activeId);
		const next = remaining[Math.min(index, remaining.length - 1)];
		if (next) {
			setTabs(remaining);
			setActiveId(next.id);
		} else {
			const id = createViewId();
			setTabs([{ id, title: "" }]);
			setActiveId(id);
		}
	};
	return (
		<div className="flex h-full min-h-0 flex-col">
			<div className="flex shrink-0 items-center gap-1 border-b p-1">
				<fieldset
					className="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto"
					aria-label={t("sidebarBrowser.tabs")}
				>
					{tabs.map(({ id, title }) => (
						<Button
							key={id}
							variant={id === activeId ? "secondary" : "ghost"}
							size="xs"
							className="min-w-0 max-w-36"
							aria-pressed={id === activeId}
							onClick={() => setActiveId(id)}
						>
							<span className="truncate">
								{title || t("sidebarBrowser.newTab")}
							</span>
						</Button>
					))}
				</fieldset>
				<Button
					variant="ghost"
					size="icon-xs"
					aria-label={t("sidebarBrowser.newTab")}
					data-ui-action="browser.tab.new"
					onClick={addTab}
				>
					<Plus aria-hidden />
				</Button>
				<Button
					variant="ghost"
					size="icon-xs"
					aria-label={t("sidebarBrowser.closeTab")}
					data-ui-action="browser.tab.close"
					onClick={closeTab}
				>
					<X aria-hidden />
				</Button>
			</div>
			{tabs.map(({ id }) => (
				<div key={id} hidden={id !== activeId} className="min-h-0 flex-1">
					<SidebarBrowserTab
						viewId={id}
						visible={visible && id === activeId}
						onTitle={setTitle}
					/>
				</div>
			))}
		</div>
	);
}

function SidebarBrowserTab({
	viewId,
	visible,
	onTitle,
}: {
	viewId: string;
	visible: boolean;
	onTitle: (id: string, title: string) => void;
}) {
	const { t } = useTranslation("app");
	const [url, setUrl] = useState("");
	const [draft, setDraft] = useState<string>();
	const [nativeReset, setNativeReset] = useState(false);
	const [page, setPage] = useState<SidebarBrowserState | null>(null);
	const [error, setError] = useState<string>();
	const [invalidAddress, setInvalidAddress] = useState(false);
	useEffect(() => {
		if (nativeReset) setNativeReset(false);
	}, [nativeReset]);
	const modalOpen = useAnyModalOverlayOpen();
	const modalOpenRef = useRef(modalOpen);
	const scheduleRef = useRef<(() => void) | null>(null);
	const [backdrop, setBackdrop] = useState<string | null>(null);
	const annotationPreview = useRef<string | null>(null);
	const showAnnotationPreview = useCallback((src: string | null) => {
		annotationPreview.current = src;
		if (src) flushSync(() => setBackdrop(src));
		scheduleRef.current?.();
	}, []);
	useEffect(() => {
		modalOpenRef.current = modalOpen;
		scheduleRef.current?.();
	}, [modalOpen]);
	const content = useRef<HTMLDivElement>(null);
	const address = useRef<HTMLInputElement>(null);
	const lifecycle = useRef(Promise.resolve());
	const submit = useCallback(
		(command: SidebarBrowserCommand) => {
			const task = lifecycle.current.then(() =>
				browserCommand(viewId, command),
			);
			lifecycle.current = task.then(
				() => undefined,
				() => undefined,
			);
			return task;
		},
		[viewId],
	);
	const applyPage = useCallback((state: SidebarBrowserState | null) => {
		if (state) setPage((old) => (samePage(old, state) ? old : state));
	}, []);
	const supported = supportsSidebarBrowser();
	const active = supported && visible && Boolean(url) && !error;
	const urlRef = useRef(url);
	urlRef.current = page?.url || url;

	useEffect(() => {
		if (!visible) return;
		const frame = requestAnimationFrame(() => {
			address.current?.focus({ preventScroll: true });
		});
		return () => cancelAnimationFrame(frame);
	}, [visible]);
	useEffect(
		() => () => {
			if (supported) void submit({ kind: "close" }).catch(() => undefined);
		},
		[submit, supported],
	);

	useEffect(() => {
		if (!active || !content.current || nativeReset) {
			setBackdrop(null);
			return;
		}
		const element = content.current;
		let stopped = false;
		let pending = false;
		let nativeVisible = false;
		let previousBounds = "";
		let frame = 0;
		const obscured = () =>
			Boolean(annotationPreview.current) ||
			modalOpenRef.current ||
			Boolean(document.querySelector(NATIVE_WEBVIEW_OVERLAY_SELECTOR));
		const visibleBounds = () =>
			document.visibilityState !== "hidden" &&
			!document.body.classList.contains(DOCKVIEW_DRAGGING_CLASS) &&
			!document.body.classList.contains("agentero-rail-dragging") &&
			!obscured()
				? boundsFor(element)
				: null;
		const synchronize = () => {
			frame = 0;
			const bounds = visibleBounds();
			const key = bounds ? JSON.stringify(bounds) : "hidden";
			if (pending || previousBounds === key) return;
			pending = true;
			void (async () => {
				if (
					!bounds &&
					nativeVisible &&
					obscured() &&
					!annotationPreview.current
				) {
					const result = await commands.sidebarBrowserSnapshot(viewId);
					if (result.status === "error") throw new Error(result.error);
					if (result.data) {
						const image = new Image();
						image.src = `data:${result.data.mimeType};base64,${result.data.data}`;
						await image.decode();
						if (stopped) return;
						// Native child views cover DOM overlays; paint their last frame before yielding.
						flushSync(() => setBackdrop(image.src));
					}
				}
				if (stopped) return;
				const nextBounds = visibleBounds();
				const state = await submit(
					nextBounds
						? { kind: "show", bounds: nextBounds, url: urlRef.current }
						: { kind: "hide" },
				);
				if (stopped) return;
				nativeVisible = Boolean(nextBounds);
				previousBounds = nextBounds ? JSON.stringify(nextBounds) : "hidden";
				applyPage(state);
				if (nextBounds) setBackdrop(null);
			})()
				.catch((failure: unknown) => {
					if (!stopped) {
						const message = errorText(failure);
						setError(message);
						notifyError(message);
					}
				})
				.finally(() => {
					pending = false;
					if (!stopped) schedule();
				});
		};
		const schedule = () => {
			if (!frame) frame = requestAnimationFrame(synchronize);
		};
		scheduleRef.current = schedule;
		const resize = new ResizeObserver(schedule);
		resize.observe(element);
		// The rail pins its content width while it slides (see index.css), so
		// this element's own box is stable; track the panel's clip instead or
		// the native web view keeps the pre-slide bounds.
		const rail = element.closest("[data-panel]");
		if (rail) resize.observe(rail);
		const mutations = new MutationObserver(schedule);
		mutations.observe(document.body, {
			childList: true,
			subtree: true,
			attributes: true,
			attributeFilter: ["class"],
		});
		window.addEventListener("resize", schedule);
		document.addEventListener("visibilitychange", schedule);
		schedule();
		const poll = setInterval(() => {
			if (pending || !previousBounds || previousBounds === "hidden") return;
			pending = true;
			void submit({ kind: "read" })
				.then((state) => {
					if (!stopped) applyPage(state);
				})
				.catch(() => undefined)
				.finally(() => {
					pending = false;
					if (!stopped) schedule();
				});
		}, 1000);
		return () => {
			stopped = true;
			scheduleRef.current = null;
			cancelAnimationFrame(frame);
			clearInterval(poll);
			resize.disconnect();
			mutations.disconnect();
			window.removeEventListener("resize", schedule);
			document.removeEventListener("visibilitychange", schedule);
			void submit({ kind: "hide" }).catch(() => undefined);
		};
	}, [active, viewId, applyPage, submit, nativeReset]);

	const current = page?.url || url;
	const title = page?.title || (current ? new URL(current).hostname : "");
	useEffect(() => onTitle(viewId, title), [onTitle, viewId, title]);

	const send = (command: SidebarBrowserCommand) => {
		void submit(command)
			.then(applyPage)
			.catch((failure: unknown) => notifyError(errorText(failure)));
	};

	const navigate = () => {
		const next = sidebarBrowserUrl(draft ?? current, true);
		if (!next) {
			setInvalidAddress(true);
			return;
		}
		if (!supported) {
			openExternalUrl(next);
			return;
		}
		setUrl(next);
		setDraft(undefined);
		setError(undefined);
		if (page) send({ kind: "navigate", url: next });
	};

	return (
		<div
			data-sidebar-view={viewId}
			className="flex h-full min-h-0 min-w-0 flex-col bg-background"
		>
			<form
				className="flex min-w-0 shrink-0 items-center gap-0.5 border-b px-1.5 py-1"
				onSubmit={(event) => {
					event.preventDefault();
					navigate();
				}}
			>
				{supported && (
					<>
						<Button
							type="button"
							variant="ghost"
							size="icon-xs"
							data-ui-action="browser.back"
							aria-label={t("sidebarBrowser.back")}
							disabled={!page?.canGoBack}
							onClick={() => send({ kind: "back" })}
						>
							<ArrowLeft aria-hidden />
						</Button>
						<Button
							type="button"
							variant="ghost"
							size="icon-xs"
							data-ui-action="browser.forward"
							aria-label={t("sidebarBrowser.forward")}
							disabled={!page?.canGoForward}
							onClick={() => send({ kind: "forward" })}
						>
							<ArrowRight aria-hidden />
						</Button>
						<Button
							type="button"
							variant="ghost"
							size="icon-xs"
							data-ui-action="browser.reload"
							aria-label={t("sidebarBrowser.reload")}
							disabled={!url}
							onClick={() => {
								if (error) {
									setError(undefined);
								} else send({ kind: "reload" });
							}}
						>
							<RotateCw aria-hidden />
						</Button>
					</>
				)}
				<Input
					ref={address}
					value={draft ?? current}
					onChange={(event) => {
						setDraft(event.target.value);
						setInvalidAddress(false);
					}}
					onFocus={(event) => event.target.select()}
					onKeyDown={(event) => {
						if (event.key === "Escape") {
							setDraft(undefined);
							setInvalidAddress(false);
						}
					}}
					data-ui-action="browser.address"
					aria-label={t("sidebarBrowser.address")}
					placeholder={t("sidebarBrowser.address")}
					aria-invalid={invalidAddress}
					spellCheck={false}
					autoComplete="off"
					className="h-7 flex-1 text-xs"
				/>
				<Button
					type="button"
					onClick={navigate}
					variant="ghost"
					size="icon-xs"
					data-ui-action="browser.navigate"
					aria-label={t("sidebarBrowser.openAddress")}
				>
					<ArrowRight aria-hidden />
				</Button>
				{supported ? (
					<SidebarBrowserAnnotations
						container={content}
						active={visible}
						onPreviewChange={showAnnotationPreview}
						viewId={viewId}
						disabled={!page?.url || page.loading}
						prepare={async () => {
							const bounds = content.current && boundsFor(content.current);
							if (!bounds)
								throw new Error(t("sidebarBrowser.annotationFailed"));
							await submit({ kind: "show", bounds, url: current });
						}}
					/>
				) : null}
				{supported && (
					<SidebarBrowserCookies
						viewId={viewId}
						url={current}
						onReset={() => {
							setUrl(current);
							setPage(null);
							setNativeReset(true);
						}}
					/>
				)}
				<Button
					type="button"
					variant="ghost"
					size="icon-xs"
					data-ui-action="browser.external"
					aria-label={t("sidebarBrowser.external")}
					disabled={!current}
					onClick={() => openExternalUrl(current)}
				>
					<ExternalLink aria-hidden />
				</Button>
			</form>
			<div
				ref={content}
				className="relative min-h-0 flex-1 overflow-hidden"
				aria-busy={page?.loading}
			>
				{backdrop ? (
					<img
						src={backdrop}
						alt=""
						aria-hidden
						className="pointer-events-none absolute inset-0 h-full w-full select-none"
					/>
				) : null}
				{(!supported || !url || error) && (
					<EmptyState className="h-full gap-2 px-4 text-center text-sm">
						<Globe className="size-5 text-muted-foreground" aria-hidden />
						<span>
							{error ||
								t(
									supported
										? "sidebarBrowser.address"
										: "sidebarBrowser.desktopOnly",
								)}
						</span>
					</EmptyState>
				)}
			</div>
		</div>
	);
}
