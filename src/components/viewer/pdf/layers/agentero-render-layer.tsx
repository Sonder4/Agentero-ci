import { useDocumentState } from "@embedpdf/core/react";
import { ignore, PdfErrorCode, type Rotation } from "@embedpdf/models";
import { useDocumentManagerCapability } from "@embedpdf/plugin-document-manager/react";
import { useRenderCapability } from "@embedpdf/plugin-render/react";
import {
	type CSSProperties,
	type RefObject,
	useEffect,
	useLayoutEffect,
	useMemo,
	useRef,
	useState,
} from "react";
import {
	createPageBitmap,
	type PageBitmap,
	pageBitmapCache,
	pagePreviewCache,
} from "@/components/viewer/pdf/layers/page-bitmap-cache";

type AgenteroRenderLayerProps = {
	pageRef: RefObject<HTMLDivElement | null>;
	documentId: string;
	pageIndex: number;
	scale?: number;
	dpr?: number;
	preview?: boolean;
	settleMs?: number;
	className?: string;
	style?: CSSProperties;
};

export function PdfPageBitmapCacheLifecycle() {
	const { provides: documents } = useDocumentManagerCapability();
	useEffect(() => {
		if (!documents) return;
		const unsubscribe = documents.onDocumentClosed((id) => {
			pageBitmapCache.clear(documents, id);
			pagePreviewCache.clear(documents, id);
		});
		return () => {
			unsubscribe();
			pageBitmapCache.clear(documents);
			pagePreviewCache.clear(documents);
		};
	}, [documents]);
	return null;
}

export function pdfPageRenderRotation(
	documentState: ReturnType<typeof useDocumentState>,
	pageIndex: number,
): Rotation {
	// `normalizeRotation: true` reports the unrotated content-space size and
	// keeps /Rotate in `page.rotation`; the raster is only upright when the
	// caller re-applies it (see test/pdf-page-rotation.test.ts).
	const pageRotation = documentState?.document?.pages[pageIndex]?.rotation ?? 0;
	return ((((pageRotation + (documentState?.rotation ?? 0)) % 4) + 4) %
		4) as Rotation;
}

export function AgenteroRenderLayer({
	pageRef,
	documentId,
	pageIndex,
	scale: scaleOverride,
	dpr: dprOverride,
	preview = false,
	settleMs = 0,
	className,
	style,
}: AgenteroRenderLayerProps) {
	const { provides: renderProvides } = useRenderCapability();
	const { provides: documents } = useDocumentManagerCapability();
	const bitmapCache = preview ? pagePreviewCache : pageBitmapCache;
	const documentState = useDocumentState(documentId);
	const [image, setImage] = useState<{
		scope: object;
		documentId: string;
		pageIndex: number;
		key: string;
		bitmap: PageBitmap;
	} | null>(null);
	const imageRef = useRef<HTMLImageElement>(null);
	const refreshVersion = useMemo(() => {
		if (!documentState) return 0;
		return documentState.pageRefreshVersions[pageIndex] || 0;
	}, [documentState, pageIndex]);
	const actualScale = useMemo(() => {
		if (preview) return 0.5;
		if (scaleOverride !== undefined) return scaleOverride;
		return documentState?.scale ?? 1;
	}, [preview, scaleOverride, documentState?.scale]);
	const actualDpr = useMemo(() => {
		if (preview) return 1;
		if (dprOverride !== undefined) return dprOverride;
		return window.devicePixelRatio;
	}, [preview, dprOverride]);
	const rotation = useMemo(
		() => pdfPageRenderRotation(documentState, pageIndex),
		[documentState, pageIndex],
	);
	// The render plugin throws when the document is still opening (hidden
	// translation display documents load asynchronously). Wait for the loaded
	// state; the static per-page preview stays visible until then.
	const loadedDocument =
		documentState?.status === "loaded" ? documentState.document : null;
	const pageRevision = `|${rotation}|${refreshVersion}`;
	const renderKey = `${actualScale}|${actualDpr}${pageRevision}`;

	useLayoutEffect(() => {
		const cached =
			documents && bitmapCache.get(documents, documentId, pageIndex);
		setImage(cached ? { ...cached, pageIndex } : null);
	}, [bitmapCache, documents, documentId, pageIndex]);

	const displayedBitmap =
		loadedDocument &&
		image?.scope === documents &&
		image?.documentId === documentId &&
		image.pageIndex === pageIndex &&
		image.key.endsWith(pageRevision)
			? image.bitmap
			: null;
	useLayoutEffect(() => {
		const element = imageRef.current;
		if (!displayedBitmap || !element) return;
		const { url, release } = displayedBitmap.retain();
		element.src = url;
		return release;
	}, [displayedBitmap]);

	const [shouldRender, setShouldRender] = useState(false);
	useEffect(() => {
		const page = pageRef.current;
		if (!page) return;
		if (typeof IntersectionObserver === "undefined") {
			setShouldRender(true);
			return;
		}
		const viewport = page.closest("[data-pdf-viewport]");
		const rootMargin = preview && viewport ? "175%" : "0px";
		let timer: number | undefined;
		let intersects = false;
		const update = () => {
			window.clearTimeout(timer);
			if (intersects && settleMs) {
				setShouldRender(false);
				timer = window.setTimeout(() => setShouldRender(true), settleMs);
			} else {
				setShouldRender(intersects);
			}
		};
		const observer = new IntersectionObserver(
			(entries) => {
				intersects = entries.at(-1)?.isIntersecting ?? false;
				update();
			},
			{ root: viewport, rootMargin },
		);
		observer.observe(page);
		if (settleMs)
			viewport?.addEventListener("scroll", update, { passive: true });
		return () => {
			if (settleMs) viewport?.removeEventListener("scroll", update);
			window.clearTimeout(timer);
			observer.disconnect();
		};
	}, [pageRef, preview, settleMs]);

	const displayedKey = displayedBitmap ? image?.key : undefined;

	useEffect(() => {
		if (
			!renderProvides ||
			!documents ||
			!shouldRender ||
			!loadedDocument ||
			displayedKey === renderKey
		)
			return;
		const cached = bitmapCache.get(documents, documentId, pageIndex);
		if (cached?.key === renderKey) {
			setImage({ ...cached, pageIndex });
			return;
		}
		const task = renderProvides.forDocument(documentId).renderPage({
			pageIndex,
			options: { scaleFactor: actualScale, dpr: actualDpr, rotation },
		});
		let settled = false;
		let cancelled = false;
		task.wait((blob) => {
			settled = true;
			if (cancelled || documents.getDocument(documentId) !== loadedDocument)
				return;
			const next = {
				scope: documents,
				documentId,
				key: renderKey,
				bitmap: createPageBitmap(blob),
			};
			bitmapCache.store(next, pageIndex);
			setImage({ ...next, pageIndex });
		}, ignore);
		return () => {
			cancelled = true;
			if (settled) return;
			task.abort({
				code: PdfErrorCode.Cancelled,
				message: "canceled render task",
			});
		};
	}, [
		documentId,
		pageIndex,
		actualScale,
		actualDpr,
		rotation,
		renderProvides,
		documents,
		renderKey,
		displayedKey,
		shouldRender,
		loadedDocument,
		bitmapCache,
	]);

	if (!displayedBitmap) return null;
	return (
		<img
			ref={imageRef}
			alt=""
			aria-hidden="true"
			draggable={false}
			className={className}
			style={{ width: "100%", height: "100%", ...style }}
		/>
	);
}
