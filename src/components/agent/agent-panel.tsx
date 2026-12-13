import type {
	KeyboardEvent as ReactKeyboardEvent,
	PointerEvent as ReactPointerEvent,
} from "react";
import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
	AgentAskUserSurface,
	isAskUserSurfaceActive,
} from "@/components/agent/agent-ask-user-surface";
import {
	AgentBridgeNotice,
	agentBridgeNoticePlacement,
} from "@/components/agent/agent-bridge-notice";
import { AgentComposer } from "@/components/agent/agent-composer";
import { SidebarHistoryTrailing } from "@/components/agent/agent-history";
import { AgentPinnedPlan } from "@/components/agent/agent-pinned-plan";
import { AgentReviewRow } from "@/components/agent/agent-review-row";
import {
	AgentTeamActivity,
	AgentTeamRow,
	AgentWorkerView,
} from "@/components/agent/agent-team";
import { ChatTranscript } from "@/components/agent/chat-transcript";
import { ComposerModelSelector } from "@/components/agent/composer/composer-model-selector";
import {
	useAgentBridgeGate,
	useFailRunsOnBridgeLoss,
} from "@/components/agent/hooks/use-agent-bridge-gate";
import { useAgentTeam } from "@/components/agent/hooks/use-agent-team";
import { PiProjectTrustNotice } from "@/components/agent/pi-project-trust-notice";
import type { AgentPanelProps } from "@/components/agent/types";
import { useAgentPanel } from "@/components/agent/use-agent-panel";
import { PaneHeader } from "@/components/shell/pane-header";
import {
	useWindowCaptionInRail,
	WindowCaptionButtons,
} from "@/components/shell/window-caption-buttons";
import {
	agentSessionStore,
	getActiveLines,
	isActiveTabRunning,
	useAgentSessionStore,
	useAgentSessionStoreApi,
} from "@/lib/agent/agent-session-store";
import {
	type AgentPanelRequest,
	agentPanelRequestStore,
	setAgentPanelListening,
	takeAgentPanelRequest,
} from "@/lib/agent/panel-requests";
import { readPaperSessions } from "@/lib/agent/paper-sessions";
import { errorText } from "@/lib/core/error";
import { notifyError } from "@/lib/core/notify";
import { cn } from "@/lib/core/utils";

const COMPOSER_DEFAULT_HEIGHT_PX = 208;
const COMPOSER_MIN_HEIGHT_PX = 88;
/** Ceiling only until the panel body is measured; then the transcript floor wins. */
const COMPOSER_MAX_HEIGHT_PX = 360;
const COMPOSER_COMPACT_THRESHOLD_PX = 160;
/** Below this app window height, prefer compact as the starting composer size. */
const WINDOW_COMPACT_THRESHOLD_PX = 600;
const TRANSCRIPT_MIN_HEIGHT_PX = 160;

const ComposerModelSelectorMemo = memo(ComposerModelSelector);

function initialComposerHeightPx(): number {
	if (typeof window === "undefined") return COMPOSER_DEFAULT_HEIGHT_PX;
	return window.innerHeight < WINDOW_COMPACT_THRESHOLD_PX
		? COMPOSER_COMPACT_THRESHOLD_PX
		: COMPOSER_DEFAULT_HEIGHT_PX;
}

export type { AgentPanelProps } from "@/components/agent/types";

export const AgentPanel = memo(function AgentPanel({
	vaultPath,
	selectedPath = null,
	selectedPaperTitle = null,
	vaultMarkdownPaths = [],
	vaultDirectoryPaths = [],
	vaultPaperPaths = [],
	paperMetaByRelPath = null,
	paperTreeLabelMode = "title-author",
	className,
	headerActions,
	autoFocus = false,
	title: panelTitle,
	onOpenAgentSettings,
	onOpenSource,
	initialAgentId = null,
	onAgentChange,
	openHistoryItem = null,
	onOpenHistoryHandled,
	restoringHistory = false,
	suppressHistoryImport = false,
	wide = false,
}: AgentPanelProps) {
	const { t } = useTranslation("agent");
	const captionInRail = useWindowCaptionInRail();
	const title = panelTitle ?? t("tabs.new");
	const leadSessionId = useAgentSessionStore((s) => s.activeTabId);
	const leadProviderId = useAgentSessionStore(
		(s) =>
			s.sessions.find((session) => session.id === s.activeTabId)
				?.providerSessionId ?? null,
	);
	const team = useAgentTeam(
		vaultPath,
		leadSessionId,
		leadProviderId,
		useAgentSessionStore(isActiveTabRunning),
	);
	const conversationTitle = useAgentSessionStore(
		(s) => s.sessions.find((session) => session.id === s.activeTabId)?.title,
	);
	const panel = useAgentPanel({
		teamId: team.team?.id,
		vaultPath,
		selectedPath,
		selectedPaperTitle,
		vaultMarkdownPaths,
		vaultDirectoryPaths,
		vaultPaperPaths,
		paperMetaByRelPath,
		paperTreeLabelMode,
		initialAgentId,
		onAgentChange,
		openHistoryItem,
		onOpenHistoryHandled,
		suppressHistoryImport,
	});
	const bridgeGate = useAgentBridgeGate();
	const bridgeUnavailable = bridgeGate !== "available";
	useFailRunsOnBridgeLoss(bridgeGate, panel.failSession);
	team.sendReportsRef.current = (text) =>
		panel.send(text, {
			fromQueue: true,
			contextPaths: [],
			skillIds: [],
			selections: [],
			visualDrafts: [],
			images: [],
		});
	const bodyRef = useRef<HTMLDivElement>(null);
	const [composerHeightPx, setComposerHeightPx] = useState(
		initialComposerHeightPx,
	);
	// Until the user resizes, the composer hugs its content (height is only a
	// cap). After a drag / key resize it holds the chosen height; double-click
	// the handle to go back to auto.
	const [composerHeightPinned, setComposerHeightPinned] = useState(false);
	// Track short-window edge so we only auto-collapse once when crossing below
	// the threshold — never lock the user out of dragging back to expanded.
	const windowWasShortRef = useRef(
		typeof window !== "undefined" &&
			window.innerHeight < WINDOW_COMPACT_THRESHOLD_PX,
	);

	const clampComposerHeight = useCallback((height: number) => {
		const bodyHeight = bodyRef.current?.getBoundingClientRect().height ?? 0;
		const availableMax =
			bodyHeight > 0
				? Math.max(
						COMPOSER_MIN_HEIGHT_PX,
						bodyHeight - TRANSCRIPT_MIN_HEIGHT_PX,
					)
				: COMPOSER_MAX_HEIGHT_PX;
		return Math.min(Math.max(height, COMPOSER_MIN_HEIGHT_PX), availableMax);
	}, []);

	useEffect(() => {
		const handleResize = () => {
			const short = window.innerHeight < WINDOW_COMPACT_THRESHOLD_PX;
			const crossedIntoShort = short && !windowWasShortRef.current;
			windowWasShortRef.current = short;
			setComposerHeightPx((height) => {
				const next = crossedIntoShort
					? Math.min(height, COMPOSER_COMPACT_THRESHOLD_PX)
					: height;
				return clampComposerHeight(next);
			});
		};
		handleResize();
		window.addEventListener("resize", handleResize);
		return () => window.removeEventListener("resize", handleResize);
	}, [clampComposerHeight]);

	/** Rendered composer height, so a resize starts where the box really is. */
	const measureComposerHeight = useCallback(() => {
		const shell = bodyRef.current?.querySelector<HTMLElement>(
			"[data-composer-drop-shell]",
		);
		const measured = shell?.getBoundingClientRect().height ?? 0;
		return measured > 0 ? measured : composerHeightPx;
	}, [composerHeightPx]);

	const onComposerResizePointerDown = useCallback(
		(event: ReactPointerEvent<HTMLButtonElement>) => {
			if (event.button !== 0) return;
			event.preventDefault();
			const startY = event.clientY;
			const startHeight = measureComposerHeight();

			const handlePointerMove = (moveEvent: PointerEvent) => {
				const deltaY = startY - moveEvent.clientY;
				setComposerHeightPinned(true);
				setComposerHeightPx(clampComposerHeight(startHeight + deltaY));
			};
			const handlePointerUp = () => {
				window.removeEventListener("pointermove", handlePointerMove);
				window.removeEventListener("pointerup", handlePointerUp);
			};

			window.addEventListener("pointermove", handlePointerMove);
			window.addEventListener("pointerup", handlePointerUp, { once: true });
		},
		[clampComposerHeight, measureComposerHeight],
	);
	const onComposerResizeKeyDown = useCallback(
		(event: ReactKeyboardEvent<HTMLButtonElement>) => {
			const smallStep = event.shiftKey ? 32 : 16;
			const largeStep = 64;
			let next: ((height: number) => number) | null = null;
			switch (event.key) {
				case "ArrowUp":
					next = (height) => height + smallStep;
					break;
				case "ArrowDown":
					next = (height) => height - smallStep;
					break;
				case "PageUp":
					next = (height) => height + largeStep;
					break;
				case "PageDown":
					next = (height) => height - largeStep;
					break;
				case "Home":
					next = () => COMPOSER_MIN_HEIGHT_PX;
					break;
				case "End":
					// Clamped to whatever the transcript floor leaves.
					next = () => Number.POSITIVE_INFINITY;
					break;
			}
			if (!next) return;
			event.preventDefault();
			setComposerHeightPinned(true);
			setComposerHeightPx(clampComposerHeight(next(measureComposerHeight())));
		},
		[clampComposerHeight, measureComposerHeight],
	);
	const resetComposerHeight = useCallback(() => {
		setComposerHeightPinned(false);
		setComposerHeightPx(clampComposerHeight(initialComposerHeightPx()));
	}, [clampComposerHeight]);
	// Compact is driven only by composer height so the resize handle can always
	// leave or re-enter compact, even when the app window is short.
	const composerCompact = composerHeightPx <= COMPOSER_COMPACT_THRESHOLD_PX;
	// In expanded mode the resize handle sets the ceiling for the growing draft.
	const composerDisplayHeightPx = composerCompact
		? undefined
		: composerHeightPx;
	// Once resized, the expanded composer occupies that height even when empty.
	const composerFillHeight = composerHeightPinned && !composerCompact;

	const {
		selectedPaperMeta,
		activeTabId,
		hydratingSessionId,
		selected,
		activeTabIsRunning,
		activePhase,
		submitting,
		switching,
		editingLineId,
		editingText,
		editTextareaRef,
		editCompositionProps,
		isEditBlockedByIme,
		setEditingText,
		cancelEditingMessage,
		resendEditedMessage,
		retryMessage,
		startEditingMessage,
		openSelectedAgentLogin,
		selectedLogin,
		submitComposer,
		messageQueue,
		removeQueuedMessage,
		updateQueuedMessage,
		canSteerCurrentRun,
		steering,
		steerComposer,
		steerQueued,
		historyOpen,
		setHistoryOpen,
		newConversation,
		openHistorySession,
		removeHistorySession,
		forkHistorySession,
		options,
		hasRunningSessions,
		selectAgent,
		composerText,
		onComposerTextChangeFromUser,
		composerInputRef,
		setComposerMenuDismissed,
		setMentionActiveIndex,
		setSkillActiveIndex,
		handleComposerMenuKeyDown,
		handleComposerDragOver,
		handleComposerDrop,
		currentFilePath,
		currentFileLabel,
		mentionChipPaths,
		visualDrafts,
		removeVisualDraft,
		directoryPathSet,
		paperPathSet,
		labelForPath,
		removeContextPath,
		selectedSkills,
		showMentionMenu,
		mentionBrowseRoot,
		mentionOptions,
		recentMentionPaths,
		mentionSessions,
		mentionActiveIndex,
		mentionCandidates,
		leaveMentionFolder,
		enterMentionFolder,
		attachMention,
		showSkillMenu,
		skillOptions,
		skillActiveIndex,
		attachSkill,
		removeSkill,
		showSlashMenu,
		slashOptions,
		slashActiveIndex,
		setSlashActiveIndex,
		attachSlashCommand,
		modelSelectorOpen,
		setModelSelectorOpen,
		models,
		groupedModels,
		modelId,
		selectedModelName,
		favoriteIds,
		warming,
		pickModel,
		toggleFavorite,
		collaborationOptions,
		collaborationModeId,
		pickCollaborationMode,
		effortOptions,
		reasoningEffort,
		pickReasoningEffort,
		activeUsage,
		fastAvailable,
		fastEnabled,
		setFastEnabled,
		cancelCurrentRun,
		permissionRequest,
		setPermissionRequest,
		elicitationRequest,
		setElicitationRequest,
		askUserRequest,
		setAskUserRequest,
		toolAskUserRequest,
		setToolAskUserRequest,
		answerToolAskUser,
		recordAskUserAnswers,
		switchingRef,
		submittingRef,
	} = panel;

	// Writing task list: start or open a conversation exactly like the header
	// buttons. Only the main rail panel takes these requests (Zen slots use
	// their own session stores).
	const sessionStoreApi = useAgentSessionStoreApi();
	const panelRequestRef = useRef<(request: AgentPanelRequest) => void>(
		() => undefined,
	);
	panelRequestRef.current = (request) => {
		if (request.kind === "new") {
			team.selectLeadSession([]);
			newConversation();
			return;
		}
		const item = sessionStoreApi
			.getState()
			.sessions.find(
				(session) =>
					session.id === request.sessionId ||
					session.providerSessionId === request.sessionId,
			);
		if (!item) return;
		if (request.kind === "delete") {
			// Same outcome reporting as the history list's delete.
			void removeHistorySession(item).then(
				(result) => {
					if (result.agentError)
						notifyError(t("history.deleteAgentFailed"), {
							description: result.agentError,
						});
				},
				(error: unknown) =>
					notifyError(errorText(error) || t("history.deleteFailed")),
			);
			return;
		}
		team.selectLeadSession([item.providerSessionId, item.id]);
		openHistorySession(item);
	};
	useEffect(() => {
		if (sessionStoreApi !== agentSessionStore) return;
		const run = () => {
			const request = takeAgentPanelRequest();
			if (request) panelRequestRef.current(request);
		};
		setAgentPanelListening(true);
		run();
		const unsubscribe = agentPanelRequestStore.subscribe(run);
		return () => {
			unsubscribe();
			setAgentPanelListening(false);
		};
	}, [sessionStoreApi]);

	// Questionnaire and free-text composer are mutually exclusive.
	// Boolean selector: the panel must not re-render per streaming frame.
	const transcriptEmpty = useAgentSessionStore(
		(s) => getActiveLines(s.sessions, s.activeTabId, s.draftLines).length === 0,
	);
	const relatedSessions =
		transcriptEmpty && vaultPath && panel.selectedPaperMeta?.id
			? readPaperSessions({
					vault: vaultPath,
					id: panel.selectedPaperMeta.id,
				}).filter((row) => row.agentId === panel.selectedAgentId)
			: [];
	const bridgeNoticePlacement = agentBridgeNoticePlacement({
		transcriptEmpty,
		restoring: restoringHistory || hydratingSessionId === activeTabId,
	});
	const askUserActive = isAskUserSurfaceActive({
		elicitationRequest,
		askUserRequest,
		toolAskUserRequest,
	});

	// PERF: latest-ref wrappers keep memoized children (ChatTranscript,
	// configuration) props identity-stable — the sub-hooks return plain
	// functions whose identity changes every render. Wrappers always call
	// the freshest handler, so stability never means stale closures.
	const latestTranscriptHandlersRef = useRef({
		submitComposer,
		cancelEditingMessage,
		resendEditedMessage,
		retryMessage,
		startEditingMessage,
	});
	latestTranscriptHandlersRef.current = {
		submitComposer,
		cancelEditingMessage,
		resendEditedMessage,
		retryMessage,
		startEditingMessage,
	};
	const sendSuggestion = useCallback((label: string, workflow?: string) => {
		void latestTranscriptHandlersRef.current.submitComposer(label, workflow);
	}, []);
	const handleCancelEditing = useCallback(
		() => latestTranscriptHandlersRef.current.cancelEditingMessage(),
		[],
	);
	const handleResendEdited = useCallback((lineId: string) => {
		void latestTranscriptHandlersRef.current.resendEditedMessage(lineId);
	}, []);
	const handleRetryMessage = useCallback((lineId: string) => {
		void latestTranscriptHandlersRef.current.retryMessage(lineId);
	}, []);
	const handleStartEditing = useCallback(
		(lineId: string, text: string) =>
			latestTranscriptHandlersRef.current.startEditingMessage(lineId, text),
		[],
	);
	// editCompositionProps is a fresh object literal per render while its
	// callbacks are useCallback-stable — rewrap so memo shallow-equality holds.
	const { onCompositionStart, onCompositionEnd } = editCompositionProps;
	const stableEditCompositionProps = useMemo(
		() => ({ onCompositionStart, onCompositionEnd }),
		[onCompositionStart, onCompositionEnd],
	);

	const latestPickModelRef = useRef(pickModel);
	latestPickModelRef.current = pickModel;
	const handlePickModel = useCallback(
		(id: string) => latestPickModelRef.current(id),
		[],
	);
	const toggleFastEnabled = useCallback(
		() => setFastEnabled((current) => !current),
		[setFastEnabled],
	);

	return (
		<section
			data-agent-panel
			className={cn(
				"flex h-full min-h-0 select-none flex-col bg-sidebar",
				className,
			)}
			aria-label={title}
		>
			<div className="flex min-h-0 min-w-0 flex-1 flex-col">
				<PaneHeader
					className={captionInRail ? "pr-0" : undefined}
					trailing={
						<>
							<SidebarHistoryTrailing
								historyOpen={historyOpen}
								onHistoryOpenChange={setHistoryOpen}
								activeTabId={activeTabId}
								submitting={submitting}
								headerActions={headerActions}
								onNewConversation={() => {
									team.selectLeadSession([]);
									newConversation();
								}}
								onOpenSession={(item) => {
									team.selectLeadSession([item.providerSessionId, item.id]);
									openHistorySession(item);
								}}
								onDeleteSession={removeHistorySession}
								onForkSession={forkHistorySession}
							/>
							{captionInRail ? <WindowCaptionButtons className="ml-1" /> : null}
						</>
					}
				>
					<span
						className={cn(
							"min-w-0 truncate text-xs font-medium",
							// Frameless shell: the whole title area drags the window.
							captionInRail && "block flex-1 self-stretch content-center",
						)}
						data-tauri-drag-region={captionInRail ? "" : undefined}
					>
						{conversationTitle || t("zen.untitled")}
					</span>
				</PaneHeader>

				<AgentTeamRow
					controller={team}
					agents={options}
					selectedAgentId={panel.selectedAgentId}
					disabled={!vaultPath || switching}
				/>
				{team.worker ? (
					<AgentWorkerView key={team.worker.id} controller={team} />
				) : null}
				<div
					ref={bodyRef}
					className={cn(
						"min-h-0 flex-1 flex-col",
						team.worker ? "hidden" : "flex",
					)}
				>
					{relatedSessions.length > 0 && (
						<section
							className="max-h-40 shrink-0 overflow-auto border-b p-2 text-xs"
							aria-label={t("history.relatedPaperSessions")}
						>
							<div className="px-2 py-1 text-muted-foreground">
								{t("history.relatedPaperSessions")}
							</div>
							{relatedSessions.map((row) => (
								<button
									key={row.providerSessionId}
									type="button"
									data-ui-action="agent.history.related.open"
									className="block w-full truncate rounded px-2 py-1 text-left hover:bg-accent"
									disabled={submitting || switching || activeTabIsRunning}
									onClick={() => {
										team.selectLeadSession([row.providerSessionId]);
										openHistorySession({
											...row,
											id: row.providerSessionId,
											source: "indexed",
											lines: [],
											status: "completed",
										});
									}}
								>
									{row.title || t("zen.untitled")}
								</button>
							))}
						</section>
					)}
					<ChatTranscript
						wide={wide}
						activeTabId={activeTabId}
						hydratingSessionId={hydratingSessionId}
						restoring={restoringHistory}
						compact={composerCompact}
						activeTabIsRunning={activeTabIsRunning}
						phase={activePhase}
						submitting={submitting}
						switching={switching}
						editingLineId={editingLineId}
						editingText={editingText}
						editTextareaRef={editTextareaRef}
						editCompositionProps={stableEditCompositionProps}
						isEditBlockedByIme={isEditBlockedByIme}
						onEditingTextChange={setEditingText}
						onCancelEditing={handleCancelEditing}
						onResendEdited={handleResendEdited}
						onRetry={handleRetryMessage}
						onStartEditing={handleStartEditing}
						onSendSuggestion={sendSuggestion}
						onAgentLogin={selectedLogin ? openSelectedAgentLogin : undefined}
						onOpenSource={onOpenSource}
						agentTemplate={selected?.template ?? null}
						paper={selectedPaperMeta}
						suggestionsDisabled={bridgeUnavailable}
						emptyNotice={
							bridgeNoticePlacement === "transcript" ? (
								<AgentBridgeNotice gate={bridgeGate} className="mx-0 mb-0" />
							) : null
						}
					/>

					<AgentTeamActivity controller={team} />
					<AgentReviewRow />
					<AgentPinnedPlan key={activeTabId} />

					{/* Questionnaire replaces the composer until submit/cancel. */}
					<AgentAskUserSurface
						elicitationRequest={elicitationRequest}
						onElicitationResolved={() => setElicitationRequest(null)}
						askUserRequest={askUserRequest}
						onAskUserResolved={() => setAskUserRequest(null)}
						toolAskUserRequest={toolAskUserRequest}
						onToolAskUserResolved={() => setToolAskUserRequest(null)}
						onAnswerToolAskUser={answerToolAskUser}
						onRecordAskUserAnswers={recordAskUserAnswers}
						disabled={switching}
					/>

					{!askUserActive ? (
						<>
							{bridgeNoticePlacement === "composer" ? (
								<AgentBridgeNotice gate={bridgeGate} />
							) : null}
							<PiProjectTrustNotice
								vaultPath={vaultPath}
								agentId={selected?.id}
								template={selected?.template}
								disabled={hasRunningSessions}
							/>
							<button
								type="button"
								aria-label={t("composer.resizeHandle")}
								data-ui-action="agent.composer.resize"
								title={t("composer.resizeHandle")}
								className="group relative block h-2 w-full shrink-0 cursor-row-resize touch-none border-foreground/10 border-t focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-ring"
								onPointerDown={onComposerResizePointerDown}
								onKeyDown={onComposerResizeKeyDown}
								onDoubleClick={resetComposerHeight}
							>
								<div className="-translate-x-1/2 -translate-y-1/2 absolute top-1/2 left-1/2 h-px w-12 rounded-full bg-border transition-colors group-hover:bg-foreground/35 group-active:bg-foreground/45" />
							</button>

							<AgentComposer
								selectedPath={selectedPath}
								config={
									<ComposerModelSelectorMemo
										agentOptions={options}
										activeAgent={selected}
										agentSwitchDisabled={
											hasRunningSessions || switching || submitting
										}
										onPickAgent={(option) => void selectAgent(option)}
										onOpenAgentSettings={onOpenAgentSettings}
										open={modelSelectorOpen}
										onOpenChange={setModelSelectorOpen}
										models={models}
										groupedModels={groupedModels}
										modelId={modelId}
										selectedModelName={selectedModelName}
										favoriteIds={favoriteIds}
										warming={warming}
										onPickModel={handlePickModel}
										onToggleFavorite={toggleFavorite}
										collaborationOptions={collaborationOptions}
										collaborationModeId={collaborationModeId}
										onPickCollaborationMode={pickCollaborationMode}
										effortOptions={effortOptions}
										reasoningEffort={reasoningEffort}
										onReasoningEffortChange={pickReasoningEffort}
										fastAvailable={fastAvailable}
										fastEnabled={fastEnabled}
										onToggleFast={toggleFastEnabled}
									/>
								}
								permissionRequest={permissionRequest}
								onPermissionDismiss={(id) => {
									if (permissionRequest?.requestId === id)
										setPermissionRequest(null);
								}}
								wide={wide}
								autoFocus={autoFocus}
								heightPx={composerDisplayHeightPx}
								unavailable={bridgeUnavailable}
								fillHeight={composerFillHeight}
								compact={composerCompact}
								activeTabIsRunning={activeTabIsRunning}
								switching={switching}
								submitting={submitting}
								composerText={composerText}
								onComposerTextChange={(text) => {
									onComposerTextChangeFromUser(text);
									setComposerMenuDismissed(false);
									setMentionActiveIndex(0);
									setSkillActiveIndex(0);
									setSlashActiveIndex(0);
								}}
								onSubmit={async (text, images) => {
									if (switchingRef.current || submittingRef.current) {
										// Keep PromptInput attachments when the submit is rejected.
										throw new Error("composer busy");
									}
									const ok = await submitComposer(text, undefined, images);
									if (!ok) {
										// Preserve pasted/picked images when send early-returns (e.g. no agent).
										throw new Error("composer submit rejected");
									}
								}}
								onComposerKeyDown={handleComposerMenuKeyDown}
								onComposerDragOver={handleComposerDragOver}
								onComposerDrop={handleComposerDrop}
								onDismissComposerMenu={() => setComposerMenuDismissed(true)}
								messageQueue={messageQueue}
								onRemoveQueuedMessage={removeQueuedMessage}
								onUpdateQueuedMessage={updateQueuedMessage}
								canSteerCurrentRun={canSteerCurrentRun}
								steering={steering}
								onSteerQueued={(id) => void steerQueued(id)}
								currentFilePath={currentFilePath}
								currentFileLabel={currentFileLabel}
								mentionChipPaths={mentionChipPaths}
								visualDrafts={visualDrafts}
								onRemoveVisualDraft={removeVisualDraft}
								directoryPathSet={directoryPathSet}
								paperPathSet={paperPathSet}
								labelForPath={labelForPath}
								onRemoveContextPath={removeContextPath}
								selectedSkills={selectedSkills}
								onRemoveSkill={removeSkill}
								showMentionMenu={showMentionMenu}
								mentionBrowseRoot={mentionBrowseRoot}
								mentionOptions={mentionOptions}
								recentMentionPaths={recentMentionPaths}
								mentionSessions={mentionSessions}
								mentionActiveIndex={mentionActiveIndex}
								mentionCandidates={mentionCandidates}
								onLeaveMentionFolder={leaveMentionFolder}
								onEnterMentionFolder={enterMentionFolder}
								onAttachMention={attachMention}
								onMentionActiveIndexChange={setMentionActiveIndex}
								showSkillMenu={showSkillMenu}
								skillOptions={skillOptions}
								skillActiveIndex={skillActiveIndex}
								onAttachSkill={attachSkill}
								onSkillActiveIndexChange={setSkillActiveIndex}
								showSlashMenu={showSlashMenu}
								slashOptions={slashOptions}
								slashActiveIndex={slashActiveIndex}
								onAttachSlashCommand={attachSlashCommand}
								onSlashActiveIndexChange={setSlashActiveIndex}
								activeUsage={activeUsage}
								composerInputRef={composerInputRef}
								onCancelRun={() => void cancelCurrentRun()}
								onSteer={() => void steerComposer(composerText)}
							/>
						</>
					) : null}
				</div>
			</div>
		</section>
	);
});
