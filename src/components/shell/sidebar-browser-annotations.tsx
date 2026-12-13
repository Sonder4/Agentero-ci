import { MessageSquarePlus, MousePointer2 } from "lucide-react";
import {
	type RefObject,
	useCallback,
	useEffect,
	useLayoutEffect,
	useRef,
	useState,
} from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { addSelectionToChat } from "@/components/selection/add-selection-to-chat";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import { useOverlayRegistration } from "@/hooks/use-overlay-registration";
import { promptImageToFile } from "@/lib/agent/prompt-image";
import { commands } from "@/lib/core/bindings";
import { errorText } from "@/lib/core/error";
import { notifyError } from "@/lib/core/notify";
import {
	type BrowserCapture,
	cropBrowserAnnotation,
	normalizeBrowserCapture,
} from "@/lib/web-view/browser-annotation";

const elementTypes = [
	"heading",
	"paragraph",
	"figure",
	"image",
	"table",
	"formula",
	"code",
	"list",
	"link",
	"button",
	"media",
	"frame",
	"element",
	"text",
	"region",
] as const;

type AnnotationPreview = {
	capture: BrowserCapture;
	file: File;
};

export function SidebarBrowserAnnotations({
	viewId,
	disabled,
	active,
	container,
	prepare,
	onPreviewChange,
}: {
	viewId: string;
	disabled: boolean;
	active: boolean;
	container: RefObject<HTMLDivElement | null>;
	prepare: () => Promise<void>;
	onPreviewChange: (src: string | null) => void;
}) {
	const { t } = useTranslation(["app", "common"]);
	const [picking, setPicking] = useState(false);
	const [preview, setPreview] = useState<AnnotationPreview | null>(null);
	const operation = useRef(0);
	const close = useCallback(() => {
		operation.current += 1;
		setPicking(false);
		setPreview(null);
		onPreviewChange(null);
		void commands
			.sidebarBrowserAnnotationCommand(viewId, { kind: "cancel" })
			.catch(() => undefined);
	}, [onPreviewChange, viewId]);
	useOverlayRegistration(
		`browser-annotation-${viewId}`,
		picking || preview !== null,
		close,
		{ modal: false },
	);
	useEffect(() => {
		if (!picking && !preview) return;
		const onEscape = (event: KeyboardEvent) => {
			if (event.key !== "Escape" || event.isComposing) return;
			event.preventDefault();
			event.stopImmediatePropagation();
			close();
		};
		window.addEventListener("keydown", onEscape, true);
		return () => window.removeEventListener("keydown", onEscape, true);
	}, [picking, preview, close]);
	useEffect(() => {
		if (!active) close();
	}, [active, close]);
	useEffect(
		() => () => {
			operation.current += 1;
			onPreviewChange(null);
			void commands
				.sidebarBrowserAnnotationCommand(viewId, { kind: "cancel" })
				.catch(() => undefined);
		},
		[onPreviewChange, viewId],
	);
	const start = async () => {
		if (picking) return;
		const id = ++operation.current;
		setPicking(true);
		try {
			await prepare();
			if (id !== operation.current) return;
			const theme = getComputedStyle(document.documentElement);
			const response = await commands.sidebarBrowserAnnotationCommand(viewId, {
				kind: "start",
				ui: {
					primary: theme.getPropertyValue("--primary").trim(),
					primaryForeground: theme
						.getPropertyValue("--primary-foreground")
						.trim(),
					types: Object.fromEntries(
						elementTypes.map((type) => [
							type,
							t(`sidebarBrowser.elementTypes.${type}`),
						]),
					),
				},
			});
			if (id !== operation.current) return;
			if (response.status === "error") throw new Error(response.error);
			if (!response.data) return;
			const capture = normalizeBrowserCapture(response.data);
			const backdrop = new Image();
			backdrop.src = `data:${capture.image.mimeType};base64,${capture.image.data}`;
			const [, crop] = await Promise.all([
				backdrop.decode(),
				cropBrowserAnnotation(capture.image, capture.viewport, capture.rect),
			]);
			if (id !== operation.current) return;
			setPreview({ capture, file: promptImageToFile(crop) });
			onPreviewChange(backdrop.src);
		} catch (error) {
			if (id === operation.current)
				notifyError(t("sidebarBrowser.annotationFailed"), {
					description: errorText(error),
				});
		} finally {
			if (id === operation.current) setPicking(false);
		}
	};
	const add = (comment: string) => {
		if (!preview) return;
		const { capture, file } = preview;
		close();
		addSelectionToChat(
			{
				text: capture.text || capture.title || capture.url,
				sourcePath: capture.url,
				sourceUrl: capture.url,
				sourceTitle: capture.title,
				origin: "markdown",
				surface: "web",
				comment,
			},
			file,
		);
	};
	return (
		<>
			<Button
				type="button"
				variant={picking || preview ? "secondary" : "ghost"}
				size="icon-xs"
				disabled={!picking && !preview && disabled}
				data-ui-action="browser.annotate"
				aria-label={t("sidebarBrowser.annotate")}
				aria-pressed={picking || preview !== null}
				onClick={() => (picking || preview ? close() : void start())}
			>
				<MousePointer2 aria-hidden />
			</Button>
			{preview && container.current
				? createPortal(
						<BrowserAnnotationEditor
							capture={preview.capture}
							container={container.current}
							onClose={close}
							onAdd={add}
						/>,
						container.current,
					)
				: null}
		</>
	);
}

function BrowserAnnotationEditor({
	capture,
	container,
	onClose,
	onAdd,
}: {
	capture: BrowserCapture;
	container: HTMLDivElement;
	onClose: () => void;
	onAdd: (comment: string) => void;
}) {
	const { t } = useTranslation(["app", "common"]);
	const [comment, setComment] = useState("");
	const editor = useRef<HTMLDivElement>(null);
	const input = useRef<HTMLTextAreaElement>(null);
	const [size, setSize] = useState({
		width: container.clientWidth,
		height: container.clientHeight,
		editorHeight: 120,
	});
	useLayoutEffect(() => {
		const update = () => {
			const next = {
				width: container.clientWidth,
				height: container.clientHeight,
				editorHeight: editor.current?.offsetHeight ?? 120,
			};
			setSize((old) =>
				old.width === next.width &&
				old.height === next.height &&
				old.editorHeight === next.editorHeight
					? old
					: next,
			);
		};
		const resize = new ResizeObserver(update);
		resize.observe(container);
		if (editor.current) resize.observe(editor.current);
		update();
		input.current?.focus({ preventScroll: true });
		return () => resize.disconnect();
	}, [container]);
	const padding = capture.mode === "region" ? 0 : 6;
	const left = Math.max(0, capture.rect.x - padding);
	const upper = Math.max(0, capture.rect.y - padding);
	const right = Math.min(
		capture.viewport.width,
		capture.rect.x + capture.rect.width + padding,
	);
	const lower = Math.min(
		capture.viewport.height,
		capture.rect.y + capture.rect.height + padding,
	);
	const rect = {
		x: (left / capture.viewport.width) * size.width,
		y: (upper / capture.viewport.height) * size.height,
		width: ((right - left) / capture.viewport.width) * size.width,
		height: ((lower - upper) / capture.viewport.height) * size.height,
	};
	const width = Math.min(340, Math.max(0, size.width - 16));
	const below = rect.y + rect.height + 8;
	const top = Math.max(
		8,
		below + size.editorHeight <= size.height - 8
			? below
			: rect.y - size.editorHeight - 8,
	);
	const type =
		elementTypes.find((type) => type === capture.elementType) ?? "element";
	return (
		<div
			className="absolute inset-0 z-10"
			data-browser-annotation-preview
			onPointerDown={(event) => {
				if (event.target === event.currentTarget) onClose();
			}}
		>
			<div
				className="pointer-events-none absolute rounded-sm border-[1.5px] border-primary bg-primary/5"
				style={{
					left: rect.x,
					top: rect.y,
					width: rect.width,
					height: rect.height,
				}}
			>
				<span className="absolute bottom-full left-[-1.5px] whitespace-nowrap rounded-t bg-primary px-1.5 py-0.5 text-[0.6875rem] text-primary-foreground">
					{t(`sidebarBrowser.elementTypes.${type}`)}
				</span>
			</div>
			<div
				ref={editor}
				data-annotation-ui
				className="absolute rounded-lg border bg-popover p-2 text-popover-foreground shadow-overlay"
				style={{
					width,
					left: Math.max(8, Math.min(rect.x, size.width - width - 8)),
					top,
				}}
			>
				<Textarea
					ref={input}
					value={comment}
					onChange={(event) => setComment(event.target.value)}
					maxLength={2000}
					rows={2}
					data-ui-action="browser.annotation.comment"
					aria-label={t("sidebarBrowser.annotationComment")}
					placeholder={t("sidebarBrowser.annotationComment")}
					className="min-h-14 resize-none border-0 bg-transparent px-1 py-1 shadow-none focus-visible:ring-0"
					onKeyDown={(event) => {
						if (event.key === "Escape") {
							event.preventDefault();
							event.stopPropagation();
							onClose();
						}
						if (
							event.key === "Enter" &&
							!event.shiftKey &&
							!event.nativeEvent.isComposing
						) {
							event.preventDefault();
							event.stopPropagation();
							onAdd(comment);
						}
					}}
				/>
				<div className="mt-1 flex items-center justify-between gap-2">
					<div className="flex items-center gap-1">
						<Button
							type="button"
							size="sm"
							data-ui-action="browser.annotation.add"
							onClick={() => onAdd(comment)}
						>
							<MessageSquarePlus aria-hidden />
							{t("sidebarBrowser.addAnnotationToChat")}
						</Button>
					</div>
				</div>
			</div>
		</div>
	);
}
