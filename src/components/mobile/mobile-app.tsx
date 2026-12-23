import { ArrowLeft, Circle, PanelLeft } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import agenteroLogo from "@/assets/agentero-logo.svg";
import { useBridgeStatus } from "@/components/mobile/hooks/use-bridge-status";
import { useMobileAgents } from "@/components/mobile/hooks/use-mobile-agents";
import { useMobilePapers } from "@/components/mobile/hooks/use-mobile-papers";
import { usePairOfferLinks } from "@/components/mobile/hooks/use-pair-offer-links";
import { MobileAgentPage } from "@/components/mobile/mobile-agent-page";
import { MobileDrive } from "@/components/mobile/mobile-drive";
import {
	EdgeSwipeBack,
	useHorizontalSwipe,
} from "@/components/mobile/mobile-gestures";
import { MobileHeader } from "@/components/mobile/mobile-header";
import {
	MobileAgentToolbar,
	MobileReaderModeToggle,
	MobileTabSwitch,
} from "@/components/mobile/mobile-header-actions";
import { MobileLibraryPage } from "@/components/mobile/mobile-library-page";
import { MobileNav, type MobileTab } from "@/components/mobile/mobile-nav";
import { MobilePairing } from "@/components/mobile/mobile-pairing";
import { MobileReaderPage } from "@/components/mobile/mobile-reader-page";
import { MobileSidebar } from "@/components/mobile/mobile-sidebar";
import type { MobileReaderMode } from "@/components/mobile/types";
import { PaperTitle } from "@/components/paper/paper-title";
import { ErrorBoundary } from "@/components/shell/error-boundary";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/core/utils";
import type { PaperMetadata } from "@/lib/paper/types";

export default function MobileApp() {
	const { t } = useTranslation("mobile");
	const [tab, setTab] = useState<MobileTab>("library");
	const [libraryQuery, setLibraryQuery] = useState("");
	const [sidebarOpen, setSidebarOpen] = useState(false);
	const [pairingRequested, setPairingRequested] = useState(false);
	const [pendingOffer, setPendingOffer] = useState<string | null>(null);
	const [selectedPaper, setSelectedPaper] = useState<PaperMetadata | null>(
		null,
	);
	const [readerMode, setReaderMode] = useState<MobileReaderMode>("pdf");
	const [agentSessionId, setAgentSessionId] = useState<string | null>(null);
	const [historyOpen, setHistoryOpen] = useState(false);

	const {
		status,
		setStatus,
		refreshStatus,
		expectComputer,
		pairPending,
		errorSeq,
	} = useBridgeStatus();
	const paired = status.paired;
	const connected = status.connected;
	const {
		papers,
		loading: papersLoading,
		error: papersError,
		refresh: refreshPapers,
	} = useMobilePapers({
		paired,
		connected,
		libraryVisible: tab === "library",
	});
	const {
		agents,
		loading: agentsLoading,
		selectedAgent,
		selectedAgentId,
		selectAgent,
	} = useMobileAgents({
		paired,
		connected,
		agentVisible: tab === "agent",
	});

	const acceptPairOffer = useCallback((offerUrl: string) => {
		setPendingOffer(offerUrl);
		setPairingRequested(true);
	}, []);
	usePairOfferLinks(acceptPairOffer);

	useEffect(() => {
		if (paired) return;
		setSelectedPaper(null);
		setAgentSessionId(null);
	}, [paired]);

	const closeReader = useCallback(() => {
		setSelectedPaper(null);
		setReaderMode("pdf");
	}, []);

	const handleSelectAgent = useCallback(
		(agentId: string) => {
			if (agentId === selectedAgentId) return;
			selectAgent(agentId);
			setAgentSessionId(null);
		},
		[selectedAgentId, selectAgent],
	);

	const swipeHandlers = useHorizontalSwipe(
		({ dx, dy, fromEdge, durationMs }) => {
			if (sidebarOpen || selectedPaper) return;
			if (durationMs > 500 || Math.abs(dy) > 60) return;
			const horizontal = Math.abs(dx) > Math.abs(dy) * 1.25;
			if (!horizontal) return;
			if (dx > 60 && fromEdge) {
				setSidebarOpen(true);
				return;
			}
			if (dx < -60 && tab === "library") {
				setTab("agent");
				return;
			}
			if (dx > 60 && tab === "agent") {
				setTab("library");
			}
		},
	);

	// A device the computer no longer accepts pairs again here too.
	if (!paired || status.needsRepair || pairingRequested) {
		return (
			<MobilePairing
				status={status}
				pending={pairPending}
				errorSeq={errorSeq}
				initialOffer={pendingOffer}
				onStatus={setStatus}
				onExpectComputer={expectComputer}
				onRefreshStatus={() => void refreshStatus()}
				onDone={() => {
					setPendingOffer(null);
					setPairingRequested(false);
				}}
			/>
		);
	}

	const inReader = tab === "library" && selectedPaper !== null;
	// The first sign-in timeout is retried: the dot says so too.
	const statusLabel = connected
		? t("settings.connected")
		: status.lastErrorCode === "auth_timeout"
			? t("bridgeErrors.authTimeout")
			: t("settings.offline");
	const statusDot = (
		<Circle
			className={cn(
				"size-2 shrink-0 fill-current",
				connected ? "text-emerald-500" : "text-muted-foreground",
			)}
			aria-label={statusLabel}
		>
			<title>{statusLabel}</title>
		</Circle>
	);

	return (
		<div
			className="mobile-shell flex h-dvh min-h-0 overflow-hidden bg-background text-foreground"
			{...swipeHandlers}
		>
			{/* Tablet / landscape: the desktop-style icon rail. */}
			<aside className="hidden w-14 shrink-0 flex-col items-center gap-2 border-r bg-sidebar py-3 md:flex">
				<button
					type="button"
					className="rounded-md outline-none focus-visible:ring-2 focus-visible:ring-ring"
					aria-label={t("settings.menu")}
					onClick={() => setSidebarOpen(true)}
				>
					<img src={agenteroLogo} alt="Agentero" className="size-7" />
				</button>
				<MobileNav
					tab={tab}
					onTab={setTab}
					agentTemplate={selectedAgent?.template}
				/>
			</aside>
			<main className="relative flex min-h-0 min-w-0 flex-1 flex-col">
				{inReader ? (
					<MobileHeader
						leading={
							<Button
								type="button"
								variant="ghost"
								size="icon-sm"
								className="size-9"
								aria-label={t("reader.back")}
								onClick={closeReader}
							>
								<ArrowLeft className="size-4" />
							</Button>
						}
						trailing={
							<MobileReaderModeToggle
								mode={readerMode}
								onChange={setReaderMode}
							/>
						}
					>
						<span className="line-clamp-1 min-w-0 flex-1 font-medium text-sm leading-5">
							<PaperTitle text={selectedPaper.title} />
						</span>
					</MobileHeader>
				) : (
					<MobileHeader
						leading={
							<Button
								type="button"
								variant="ghost"
								size="icon-sm"
								className="size-9 md:hidden"
								aria-label={t("settings.menu")}
								onClick={() => setSidebarOpen(true)}
							>
								<PanelLeft className="size-4" />
							</Button>
						}
						trailing={
							tab === "library" ? (
								<MobileDrive
									connected={connected}
									// The paired computer only: its id is stable across
									// reconnects, while the folder name is not. The
									// desktop keys results by Vault id itself.
									vaultKey={status.serverId ?? ""}
									onImported={refreshPapers}
								/>
							) : (
								<MobileAgentToolbar
									agents={agents}
									loading={agentsLoading}
									selectedAgentId={selectedAgentId}
									onSelectAgent={handleSelectAgent}
									onOpenHistory={() => setHistoryOpen(true)}
								/>
							)
						}
					>
						<div className="md:hidden">
							<MobileTabSwitch
								tab={tab}
								onTab={setTab}
								agentTemplate={selectedAgent?.template}
							/>
						</div>
						<span className="hidden font-medium text-sm md:inline">
							{t(`tabs.${tab}`)}
						</span>
						{statusDot}
					</MobileHeader>
				)}
				<div className="min-h-0 flex-1 overflow-hidden">
					{/* Keyed by page: leaving a page that failed clears its error. */}
					<ErrorBoundary
						key={`${tab}:${selectedPaper?.id ?? ""}`}
						label="mobile"
					>
						{tab === "library" ? (
							selectedPaper ? (
								<EdgeSwipeBack onBack={closeReader}>
									<MobileReaderPage paper={selectedPaper} mode={readerMode} />
								</EdgeSwipeBack>
							) : (
								<MobileLibraryPage
									papers={papers}
									loading={papersLoading}
									error={papersError}
									vaultName={status.vaultName}
									onRetry={() => void refreshPapers()}
									selected={selectedPaper}
									onSelect={setSelectedPaper}
									query={libraryQuery}
									onQueryChange={setLibraryQuery}
								/>
							)
						) : null}
						{tab === "agent" ? (
							<MobileAgentPage
								key={selectedAgentId ?? "default"}
								selectedAgentId={selectedAgentId}
								sessionId={agentSessionId}
								onSessionId={setAgentSessionId}
								historyOpen={historyOpen}
								onHistoryOpenChange={setHistoryOpen}
							/>
						) : null}
					</ErrorBoundary>
				</div>
			</main>
			<MobileSidebar
				open={sidebarOpen}
				status={status}
				onClose={() => setSidebarOpen(false)}
				onStatus={setStatus}
				onPairAnother={() => {
					setPendingOffer(null);
					setPairingRequested(true);
				}}
			/>
		</div>
	);
}
