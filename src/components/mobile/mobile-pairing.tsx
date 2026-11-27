import { BrowserQRCodeReader, type IScannerControls } from "@zxing/browser";
import { Camera, Keyboard, Laptop, LoaderCircle, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import agenteroLogo from "@/assets/agentero-logo.svg";
import type { ConnectRequest } from "@/components/mobile/hooks/use-bridge-status";
import { pairOfferServerId } from "@/components/mobile/hooks/use-pair-offer-links";
import { Button } from "@/components/ui/button";
import {
	Dialog,
	DialogContent,
	DialogFooter,
	DialogHeader,
	DialogTitle,
} from "@/components/ui/dialog";
import { Textarea } from "@/components/ui/textarea";
import {
	type BridgeClientStatus,
	bridgeConnect,
	listenBridgeProgress,
	type PairPendingEvent,
} from "@/lib/bridge/client";
import { bridgeErrorMessage, bridgeStatusError } from "@/lib/bridge/errors";
import { logger } from "@/lib/core/logger";

function describeBridgeError(
	message: string | undefined,
	networkPermissionMessage: string,
): string | null {
	if (!message) return null;
	if (/operation not permitted/i.test(message)) {
		return networkPermissionMessage;
	}
	return message;
}

/**
 * How a native progress phase shows up in the toast.
 *
 * The link reports `connected` once the desktop answers; a direct path probed
 * after that reports on `bridge:path`, not here. A phase this build does not
 * know is ignored, so it can never leave a spinner up.
 */
export function bridgeProgressToastKind(
	phase: string,
): "loading" | "success" | "ignore" {
	switch (phase) {
		case "relayConnecting":
		case "e2eeHandshake":
		case "pairing":
		case "authenticating":
			return "loading";
		case "connected":
		case "offlineLanConnected":
			return "success";
		default:
			return "ignore";
	}
}

/**
 * Mirrors native progress phases into one toast. Failures (pairing denied,
 * relay unreachable, handshake rejected) send no closing phase, so a
 * `lastError` from the bridge status ends a spinner that would otherwise stay.
 * `errorSeq` counts error events: a second failure often repeats the same
 * text, and only the count tells it apart from the first.
 */
export function useBridgeProgressToast(lastError?: string, errorSeq = 0) {
	const { t } = useTranslation("mobile");
	const loadingRef = useRef(false);
	// biome-ignore lint/correctness/useExhaustiveDependencies: errorSeq re-runs this for a repeated identical error.
	useEffect(() => {
		if (!lastError || !loadingRef.current) return;
		loadingRef.current = false;
		toast.dismiss("bridge-progress");
	}, [lastError, errorSeq]);
	useEffect(() => {
		let dispose: (() => void) | undefined;
		let active = true;
		void listenBridgeProgress((phase) => {
			if (!active) return;
			const kind = bridgeProgressToastKind(phase);
			if (kind === "ignore") return;
			const message = t(`connect.progress.${phase}`);
			loadingRef.current = kind === "loading";
			if (kind === "success") {
				toast.success(message, { id: "bridge-progress", duration: 2500 });
			} else {
				toast.loading(message, { id: "bridge-progress" });
			}
		}).then((fn) => {
			if (active) dispose = fn;
			else fn();
		});
		return () => {
			active = false;
			dispose?.();
			// Keep a success toast for its own duration; never leave a spinner.
			if (loadingRef.current) toast.dismiss("bridge-progress");
			loadingRef.current = false;
		};
	}, [t]);
}

/**
 * True while a pairing request for this same computer is still waiting for
 * approval on it, so a retry must not send a second one.
 *
 * `pending` alone says a request waits: it is cleared on every error event
 * and on connect. Neither `lastError` nor `paired` may veto it: an unpaired
 * link that failed stops instead of retrying, and its `lastError` stays until
 * the next status, so the old text can still show while the request the user
 * sent again (with a new code) waits; `paired` only says a profile is stored.
 */
export function isPairingInFlight(
	offerUrl: string,
	status: Pick<BridgeClientStatus, "connected" | "serverId">,
	pending: PairPendingEvent | null,
): boolean {
	if (!pending || status.connected) return false;
	const serverId = pairOfferServerId(offerUrl);
	return serverId !== null && serverId === status.serverId;
}

/**
 * Runs one callback after a successful `bridgeConnect`. The link is up by
 * then: a throwing callback is logged, not shown, and does not skip the
 * others.
 */
function runAfterConnect(name: string, callback: () => void): void {
	try {
		callback();
	} catch (cause) {
		logger.error("bridge pairing: callback after connecting failed", {
			callback: name,
			error: cause instanceof Error ? cause.message : String(cause),
		});
	}
}

export function MobilePairing({
	presentation = "phone",
	status,
	pending,
	initialOffer,
	onStatus,
	onDone,
	onAttempt,
	onExpectComputer,
	onFailed,
	onRefreshStatus,
	errorSeq = 0,
}: {
	presentation?: "phone" | "tablet";
	status: BridgeClientStatus;
	pending: PairPendingEvent | null;
	initialOffer: string | null;
	/** A `bridgeConnect` result, with the request it answers (see onExpectComputer). */
	onStatus: (status: BridgeClientStatus, request?: ConnectRequest) => void;
	onDone: () => void;
	/** Called right before a new pairing request is sent. */
	onAttempt?: () => void;
	/**
	 * Called right before `bridgeConnect` with the computer the link names, so
	 * the status hook accepts that computer's events before the call returns.
	 * Returns the request: passed back with its result to onStatus, and its
	 * undo is called if `bridgeConnect` rejects.
	 */
	onExpectComputer?: (serverId: string | null) => ConnectRequest;
	/** Called when sending the pairing request itself failed. */
	onFailed?: () => void;
	/**
	 * Reads the native status again after `bridgeConnect` rejected (see
	 * useBridgeStatus.refreshStatus): the link may have been restored.
	 */
	onRefreshStatus?: () => void;
	/** Count of bridge error events (see useBridgeStatus). */
	errorSeq?: number;
}) {
	const { t } = useTranslation("mobile");
	const tablet = presentation === "tablet";
	const [offerUrl, setOfferUrl] = useState("");
	const [connecting, setConnecting] = useState(false);
	// This screen's newest connect attempt: only it may stop the spinner.
	const attempts = useRef(0);
	const [error, setError] = useState<string | null>(null);
	const [scannerOpen, setScannerOpen] = useState(false);
	const [linkOpen, setLinkOpen] = useState(false);
	useBridgeProgressToast(status.lastError, errorSeq);
	// Why the last link attempt failed. A device the computer no longer
	// accepts gets its own notice instead.
	const statusError = status.needsRepair
		? undefined
		: bridgeStatusError(
				status,
				tablet
					? undefined
					: (raw) =>
							describeBridgeError(raw, t("errors.networkPermission")) ?? raw,
			);

	const connect = useCallback(
		async (value: string) => {
			const offer = value.trim();
			if (!offer) return;
			if (isPairingInFlight(offer, status, pending)) {
				// Retrying would replace the waiting request with a new one and
				// leave the first code pending on the computer. Keep the one the
				// user is already confirming, and say so instead of doing nothing.
				setLinkOpen(false);
				toast.info(
					t("connect.alreadyPending", {
						code: pending?.verificationCode ?? "",
					}),
					{ id: "bridge-pair-pending" },
				);
				return;
			}
			setConnecting(true);
			const attempt = ++attempts.current;
			setError(null);
			onAttempt?.();
			const request = onExpectComputer?.(pairOfferServerId(offer));
			// Without a status hook every call counts as the newest.
			const isLatest = () => request?.isLatest() ?? true;
			try {
				let next: BridgeClientStatus;
				try {
					next = await bridgeConnect({
						offerUrl: offer,
						deviceName: tablet
							? "Android tablet"
							: navigator.userAgent.includes("iPad")
								? "iPad"
								: "iPhone",
					});
				} catch (cause) {
					// A newer request was sent meanwhile: its own result decides what
					// the screen shows. Leave its progress toast, attempt and error.
					if (!isLatest()) {
						logger.warn("bridge pairing: superseded request failed", {
							raw: cause instanceof Error ? cause.message : String(cause),
						});
						return;
					}
					// Keep following the current link: the request either never
					// replaced it or the native side put it back, whose first
					// event the filter may have dropped. Read the status again.
					request?.undo();
					onRefreshStatus?.();
					toast.dismiss("bridge-progress");
					onFailed?.();
					const raw = cause instanceof Error ? cause.message : undefined;
					// Relay close codes and IPC codes become a localized sentence; the
					// raw text is written to the log for diagnosis.
					const localized = bridgeErrorMessage(cause);
					if (localized && raw) {
						logger.warn("bridge pairing failed", { raw });
					}
					const message = localized ?? raw;
					setError(
						(tablet
							? message
							: describeBridgeError(message, t("errors.networkPermission"))) ??
							t("errors.connect"),
					);
					return;
				}
				// Superseded: the hook drops this result, so leaving the pairing
				// screen now would go ahead of the newer request.
				if (!isLatest()) return;
				// The new link is in place from here on. A throwing callback must
				// not skip the others, roll the expected computer back or report a
				// failed request, and must not escape: callers do `void connect()`.
				runAfterConnect("setLinkOpen", () => setLinkOpen(false));
				runAfterConnect("onStatus", () => onStatus(next, request));
				runAfterConnect("onDone", onDone);
			} finally {
				request?.done();
				// Only this screen's newest attempt owns the spinner: an older one
				// ending first must not re-enable the buttons while the newer one
				// runs. Counted here, not by the hook: an unpair retires every
				// request there, and the spinner must still stop.
				if (attempts.current === attempt) setConnecting(false);
			}
		},
		[
			onStatus,
			onDone,
			onAttempt,
			onExpectComputer,
			onFailed,
			onRefreshStatus,
			t,
			tablet,
			status,
			pending,
		],
	);

	const handleScannedOffer = useCallback(
		(value: string) => {
			setScannerOpen(false);
			setOfferUrl(value);
			void connect(value);
		},
		[connect],
	);

	useEffect(() => {
		if (!initialOffer) return;
		setOfferUrl(initialOffer);
		setError(null);
		setLinkOpen(true);
	}, [initialOffer]);

	return (
		<div
			className={
				tablet
					? "flex w-full min-w-0 select-none flex-col px-5 py-8"
					: "mobile-shell flex h-dvh min-h-0 w-full select-none flex-col overflow-hidden bg-background px-5 pt-[max(2rem,env(safe-area-inset-top))] pb-8 sm:px-8 md:mx-auto md:max-w-md"
			}
		>
			<div className="flex flex-1 flex-col items-center justify-center">
				<img
					src={agenteroLogo}
					alt="Agentero"
					className={tablet ? "size-24 shrink-0" : "size-28"}
				/>
				<h1
					className={
						tablet
							? "mt-4 text-center font-semibold text-xl"
							: "mt-6 font-semibold text-2xl"
					}
				>
					{t("connect.title")}
				</h1>
				<div
					className={
						tablet ? "mt-6 w-full max-w-xs space-y-3" : "mt-10 w-full space-y-3"
					}
				>
					<Button
						className="w-full"
						size="lg"
						data-ui-action="bridge.pair.scan"
						disabled={connecting}
						onClick={() => {
							setError(null);
							setScannerOpen(true);
						}}
					>
						{connecting ? (
							<LoaderCircle className="size-4 animate-spin" />
						) : (
							<Camera className="size-4" />
						)}
						{connecting ? t("connect.connecting") : t("connect.camera")}
					</Button>
					<Button
						type="button"
						variant="outline"
						className="w-full"
						size="lg"
						data-ui-action="bridge.pair.enterLink"
						disabled={connecting}
						onClick={() => {
							setError(null);
							setLinkOpen(true);
						}}
					>
						<Keyboard className="size-4" />
						{t("connect.manual")}
					</Button>
				</div>
				{pending ? (
					<div className="mt-8 w-full border-l-2 border-foreground px-4 py-2">
						<p className="text-sm">{t("connect.pending")}</p>
						<p className="mt-1 select-all font-mono text-2xl tabular-nums">
							{pending.verificationCode}
						</p>
					</div>
				) : null}
				{status.needsRepair ? (
					<p className="mt-4 w-full select-text text-sm">
						{t("connect.needsRepair")}
					</p>
				) : null}
				{error || statusError ? (
					<div className="mt-4 w-full select-text text-destructive text-sm">
						<p>{error ?? statusError?.text}</p>
						{!error && statusError?.detail ? (
							<p className="mt-1 break-words text-muted-foreground text-xs">
								{statusError.detail}
							</p>
						) : null}
					</div>
				) : null}
			</div>
			{tablet ? (
				<Dialog open={scannerOpen} onOpenChange={setScannerOpen}>
					<DialogContent className="sm:max-w-lg" showCloseButton={false}>
						<DialogTitle className="sr-only">{t("connect.camera")}</DialogTitle>
						<MobileQrScanner
							embedded
							onClose={() => setScannerOpen(false)}
							onScan={handleScannedOffer}
						/>
					</DialogContent>
				</Dialog>
			) : scannerOpen ? (
				<MobileQrScanner
					onClose={() => setScannerOpen(false)}
					onScan={handleScannedOffer}
				/>
			) : null}
			<MobilePairLinkDialog
				open={linkOpen}
				offerUrl={offerUrl}
				error={error}
				connecting={connecting}
				onOfferUrlChange={setOfferUrl}
				onOpenChange={setLinkOpen}
				onConnect={() => void connect(offerUrl)}
			/>
		</div>
	);
}

function MobilePairLinkDialog({
	open,
	offerUrl,
	error,
	connecting,
	onOfferUrlChange,
	onOpenChange,
	onConnect,
}: {
	open: boolean;
	offerUrl: string;
	error: string | null;
	connecting: boolean;
	onOfferUrlChange: (value: string) => void;
	onOpenChange: (open: boolean) => void;
	onConnect: () => void;
}) {
	const { t } = useTranslation("mobile");
	return (
		<Dialog
			open={open}
			onOpenChange={(next) => {
				if (!next) onOpenChange(false);
			}}
		>
			<DialogContent className="max-w-md rounded-lg">
				<DialogHeader>
					<DialogTitle>{t("connect.paste")}</DialogTitle>
				</DialogHeader>
				<Textarea
					value={offerUrl}
					onChange={(event) => onOfferUrlChange(event.target.value)}
					placeholder={t("connect.placeholder")}
					className="min-h-28 resize-none font-mono text-base md:text-xs"
					autoCapitalize="off"
					autoCorrect="off"
					spellCheck={false}
				/>
				{error ? <p className="text-destructive text-sm">{error}</p> : null}
				<DialogFooter>
					<Button disabled={connecting || !offerUrl.trim()} onClick={onConnect}>
						{connecting ? (
							<LoaderCircle className="size-4 animate-spin" />
						) : (
							<Laptop className="size-4" />
						)}
						{connecting ? t("connect.connecting") : t("connect.action")}
					</Button>
				</DialogFooter>
			</DialogContent>
		</Dialog>
	);
}

function MobileQrScanner({
	embedded = false,
	onClose,
	onScan,
}: {
	embedded?: boolean;
	onClose: () => void;
	onScan: (value: string) => void;
}) {
	const { t } = useTranslation("mobile");
	const videoRef = useRef<HTMLVideoElement>(null);
	const controlsRef = useRef<IScannerControls | null>(null);
	const [failed, setFailed] = useState(false);

	useEffect(() => {
		const video = videoRef.current;
		if (!video) return;
		let active = true;
		const reader = new BrowserQRCodeReader();
		void reader
			.decodeFromConstraints(
				{ audio: false, video: { facingMode: { ideal: "environment" } } },
				video,
				(result, _error, controls) => {
					controlsRef.current = controls;
					if (!result || !active) return;
					controls.stop();
					onScan(result.getText());
				},
			)
			.then((controls) => {
				controlsRef.current = controls;
			})
			.catch(() => active && setFailed(true));
		return () => {
			active = false;
			controlsRef.current?.stop();
		};
	}, [onScan]);

	const scanner = (
		<>
			<div className="flex items-center justify-between">
				<p className="font-medium text-sm">{t("connect.camera")}</p>
				<Button
					type="button"
					variant="ghost"
					size="icon-sm"
					aria-label={t("connect.cancel")}
					onClick={onClose}
				>
					<X className="size-4" />
				</Button>
			</div>
			<div
				className={
					embedded
						? "relative mx-auto mt-4 aspect-square w-full max-w-[min(20rem,50dvh)] overflow-hidden border bg-black"
						: "relative my-auto aspect-square overflow-hidden border bg-black"
				}
			>
				<video
					ref={videoRef}
					className="size-full object-cover"
					muted
					playsInline
				/>
				<div className="pointer-events-none absolute inset-[15%] border-2 border-white/90" />
			</div>
			<p className="mt-5 text-center text-muted-foreground text-sm">
				{failed ? t("connect.cameraUnavailable") : t("connect.cameraHint")}
			</p>
		</>
	);
	return embedded ? (
		<div className="flex flex-col">{scanner}</div>
	) : (
		<div
			className="fixed inset-0 z-50 flex flex-col bg-background px-5 pt-[max(1.5rem,env(safe-area-inset-top))] pb-[max(1.5rem,env(safe-area-inset-bottom))]"
			role="dialog"
			aria-modal="true"
			aria-label={t("connect.camera")}
		>
			{scanner}
		</div>
	);
}
