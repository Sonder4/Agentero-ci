import { ImageIcon, Quote, Sparkles, X } from "lucide-react";
import {
	type CSSProperties,
	type KeyboardEvent,
	type DragEvent as ReactDragEvent,
	type ReactNode,
	type RefObject,
	useCallback,
	useEffect,
	useRef,
	useState,
} from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { ComposerAddMenu } from "@/components/agent/composer/composer-add-menu";
import {
	ComposerAnnotations,
	type SelectionHoverAnchor,
} from "@/components/agent/composer/composer-annotations";
import {
	ComposerImageAttachments,
	ComposerSteerControl,
	ComposerSubmitControl,
} from "@/components/agent/composer/composer-attachments";
import {
	ComposerContextChips,
	VisualReferenceCard,
} from "@/components/agent/composer/composer-context-chips";
import { ComposerDropTarget } from "@/components/agent/composer/composer-drop-target";
import type { ComposerInlineInputHandle } from "@/components/agent/composer/composer-inline-input";
import { ComposerInlineInput } from "@/components/agent/composer/composer-inline-input";
import { ComposerMentionMenu } from "@/components/agent/composer/composer-mention-menu";
import { ComposerPermission } from "@/components/agent/composer/composer-permission";
import { ComposerPermissionMode } from "@/components/agent/composer/composer-permission-mode";
import { ComposerQueue } from "@/components/agent/composer/composer-queue";
import {
	ComposerSkillMenu,
	ComposerSlashMenu,
} from "@/components/agent/composer/composer-quick-menus";
import { ComposerToolbar } from "@/components/agent/composer/composer-toolbar";
import { ComposerWorkingDir } from "@/components/agent/composer/composer-working-dir";
import { FeedReferenceCard } from "@/components/agent/composer/feed-reference-card";
import {
	PromptInput,
	PromptInputBody,
	PromptInputFooter,
	PromptInputTools,
	usePromptInputAttachments,
} from "@/components/agent/composer/prompt-input";
import { useComposerFileDrag } from "@/components/agent/hooks/use-composer-file-drag";
import type { QueuedPrompt } from "@/components/agent/types";
import { Popover, PopoverAnchor } from "@/components/ui/popover";
import { useTexRoot } from "@/hooks/use-tex-root";
import { useActiveWritingRoot } from "@/hooks/use-writing-project";
import type { AgentSkill, PermissionRequest, PromptImage } from "@/lib/agent";
import {
	useAgentSessionScope,
	useAgentSessionStore,
} from "@/lib/agent/agent-session-store";
import { annotationOrdinal } from "@/lib/agent/annotation-prompt";
import type { ChatSessionHistoryItem } from "@/lib/agent/chat-state";
import {
	extractMentionPaths,
	extractSelectionTokens,
	extractVisualIds,
} from "@/lib/agent/composer-inline-tokens";
import { openMentionTarget } from "@/lib/agent/mention-open";
import {
	COMPOSER_IMAGE_ACCEPT,
	COMPOSER_IMAGE_MAX_BYTES,
	COMPOSER_IMAGE_MAX_FILES,
	fileUiPartsToPromptImages,
	fileUiPartToPromptImage,
	promptImageToFile,
} from "@/lib/agent/prompt-image";
import {
	createSelectionContext,
	pinSelection,
} from "@/lib/agent/selection-store";
import type { AcpCommand } from "@/lib/agent/slash-commands";
import type { PdfVisualDraft } from "@/lib/agent/visual-context-store";
import { logger } from "@/lib/core/logger";
import { notifyError } from "@/lib/core/notify";
import { normalizePath } from "@/lib/core/path";
import { cn } from "@/lib/core/utils";
import { registerAgentHandoffReaders } from "@/lib/shell/workspace-broadcast";
import { texBuildStore } from "@/lib/tex/build-state";
import { editorLintStore } from "@/lib/tex/editor-lint-bridge";
import { parseLatexLog, resolveLogProblemPath } from "@/lib/tex/log-problems";
import { reviewStore } from "@/lib/writing/review";

/**
 * The first error of the Writing problems badge for this project, so the
 * composer and the badge never disagree: the editor check (of the root, or of
 * the open file), then the root's compile log, then a failed build.
 */
function currentTexError(
	texPath: string,
	texRoot: string,
	buildFailed: string,
): { message: string; sourcePath: string; line?: number } | null {
	const lint = editorLintStore.getState().current;
	const lintPath = lint ? normalizePath(lint.path) : null;
	if (
		lint &&
		(lintPath === normalizePath(texRoot) || lintPath === normalizePath(texPath))
	) {
		const error = lint.diagnostics.find((entry) => entry.severity === "error");
		if (error)
			return {
				message: error.message,
				sourcePath: lint.path,
				line: error.line,
			};
	}
	const build = texBuildStore.getState().byRoot[normalizePath(texRoot)];
	if (!build) return null;
	const problem = parseLatexLog(build.logs.join("\n")).find(
		(entry) => entry.severity === "error",
	);
	if (problem)
		return {
			message: problem.message,
			sourcePath: resolveLogProblemPath(texRoot, problem.file),
			line: problem.line,
		};
	if (build.status !== "failed") return null;
	const diagnostic = build.diagnostics.find(
		(entry) => entry.severity === "error",
	);
	return {
		message: diagnostic?.message || buildFailed,
		sourcePath: diagnostic?.path || texRoot,
		line: diagnostic?.line || undefined,
	};
}

/** Copies live attachments into the handoff snapshot (blob URLs die with this webview). */
function PublishHandoffImages() {
	const attachments = usePromptInputAttachments();
	const { scopeId } = useAgentSessionScope();
	const filesRef = useRef(attachments.files);
	filesRef.current = attachments.files;
	useEffect(() => {
		if (scopeId !== null) return;
		registerAgentHandoffReaders({
			images: async () => {
				const images: PromptImage[] = [];
				for (const file of filesRef.current) {
					const image = await fileUiPartToPromptImage(file);
					if (image) images.push(image);
				}
				return images;
			},
		});
	}, [scopeId]);
	return null;
}

/** Restores snapshot images into this webview's composer. */
function SeedHandoffImages() {
	const attachments = usePromptInputAttachments();
	const { scopeId } = useAgentSessionScope();
	const images = useAgentSessionStore((s) => s.handoff?.images);
	const deliveryId = useAgentSessionStore((s) => s.handoff?.deliveryId);
	const seededRef = useRef<string | null>(null);
	useEffect(() => {
		if (scopeId !== null || !deliveryId || !images?.length) return;
		if (seededRef.current === deliveryId) return;
		seededRef.current = deliveryId;
		attachments.add(
			images.map((image, index) => promptImageToFile(image, index)),
		);
	}, [attachments, deliveryId, images, scopeId]);
	return null;
}

export type AgentComposerProps = {
	autoFocus: boolean;
	selectedPath: string | null;
	config: ReactNode;
	permissionRequest: PermissionRequest | null;
	onPermissionDismiss: (id: string) => void;
	heightPx?: number;
	/** Occupy `heightPx` instead of only capping at it (user resized). */
	fillHeight?: boolean;
	compact?: boolean;
	/** Full-page surface: extra horizontal inset around the input shell. */
	wide?: boolean;
	/** Tablet without a computer connection: input, add menu and send are off. */
	unavailable?: boolean;
	activeTabIsRunning: boolean;
	switching: boolean;
	submitting: boolean;
	composerText: string;
	onComposerTextChange: (text: string) => void;
	onSubmit: (text: string, images?: PromptImage[]) => Promise<void>;
	onComposerKeyDown: (event: KeyboardEvent<HTMLElement>) => void;
	onComposerDragOver: (e: ReactDragEvent) => void;
	onComposerDrop: (e: ReactDragEvent) => void;
	onDismissComposerMenu: () => void;
	messageQueue: QueuedPrompt[];
	onRemoveQueuedMessage: (id: string) => void;
	onUpdateQueuedMessage?: (id: string, text: string) => void;
	canSteerCurrentRun?: boolean;
	steering?: boolean;
	onSteer?: () => void;
	onSteerQueued?: (id: string) => void;
	currentFilePath: string | null;
	currentFileLabel: string;
	mentionChipPaths: string[];
	visualDrafts: PdfVisualDraft[];
	onRemoveVisualDraft: (id: string) => void;
	directoryPathSet: ReadonlySet<string>;
	paperPathSet: ReadonlySet<string>;
	labelForPath: (path: string) => string;
	onRemoveContextPath: (path: string) => void;
	selectedSkills: AgentSkill[];
	onRemoveSkill: (skillId: string) => void;
	showMentionMenu: boolean;
	mentionBrowseRoot: string | null;
	mentionOptions: string[];
	recentMentionPaths: string[];
	mentionSessions: ReadonlyMap<string, ChatSessionHistoryItem>;
	mentionActiveIndex: number;
	mentionCandidates: string[];
	onLeaveMentionFolder: () => void;
	onEnterMentionFolder: (path: string) => void;
	onAttachMention: (path: string) => void;
	onMentionActiveIndexChange: (index: number) => void;
	showSkillMenu: boolean;
	skillOptions: AgentSkill[];
	skillActiveIndex: number;
	onAttachSkill: (skill: AgentSkill) => void;
	onSkillActiveIndexChange: (index: number) => void;
	showSlashMenu: boolean;
	slashOptions: AcpCommand[];
	slashActiveIndex: number;
	onAttachSlashCommand: (command: AcpCommand) => void;
	onSlashActiveIndexChange: (index: number) => void;
	activeUsage: { used: number; size: number } | null;
	onCancelRun: () => void;
	composerInputRef: RefObject<ComposerInlineInputHandle | null>;
};

type ReferenceHover = {
	kind: "selection" | "visual" | "plaza";
	id: string;
	anchor: HTMLElement;
};

export function AgentComposer(props: AgentComposerProps) {
	const {
		autoFocus,
		heightPx,
		fillHeight = false,
		compact = false,
		wide = false,
		unavailable = false,
		activeTabIsRunning,
		switching,
		submitting,
		composerText,
		onComposerTextChange,
		onSubmit,
		onComposerKeyDown,
		onComposerDragOver,
		onComposerDrop,
		onDismissComposerMenu,
		visualDrafts,
		showMentionMenu,
		showSkillMenu,
		showSlashMenu,
		mentionActiveIndex,
		skillActiveIndex,
		slashActiveIndex,
		onCancelRun,
	} = props;
	const { t } = useTranslation("agent");
	const texPath = props.selectedPath?.toLowerCase().endsWith(".tex")
		? props.selectedPath
		: null;
	// The project view compiles the tab's writing root, not necessarily the open file.
	const writingRoot = useActiveWritingRoot();
	const texRoot = useTexRoot(texPath ? (writingRoot ?? texPath) : null);
	const { t: tSidebar } = useTranslation("sidebar");
	const reviewing = useStore(reviewStore, (state) => state.task !== null);
	const hasComposerText = Boolean(composerText.trim());
	const selections = extractSelectionTokens(composerText);
	const hasVisualDrafts = extractVisualIds(composerText).some((id) =>
		visualDrafts.some((draft) => draft.id === id),
	);
	// Attachments live inside PromptInput; base gate ignores them (see ComposerSubmitControl).
	const canSubmitBase = hasComposerText || hasVisualDrafts;
	const composerMenuOpen = showMentionMenu || showSkillMenu || showSlashMenu;
	const hasQueuedMessages = props.messageQueue.length > 0;
	const [referenceHover, setReferenceHover] = useState<ReferenceHover | null>(
		null,
	);
	const hoverOpenTimer = useRef<number | null>(null);
	const hoverCloseTimer = useRef<number | null>(null);
	const referenceHoverRef = useRef(referenceHover);
	referenceHoverRef.current = referenceHover;
	const pendingHoverRef = useRef<ReferenceHover | null>(null);
	const clearHoverTimers = useCallback(() => {
		if (hoverOpenTimer.current != null) {
			window.clearTimeout(hoverOpenTimer.current);
			hoverOpenTimer.current = null;
		}
		if (hoverCloseTimer.current != null) {
			window.clearTimeout(hoverCloseTimer.current);
			hoverCloseTimer.current = null;
		}
	}, []);
	const onReferencePointer = useCallback(
		(
			kind: ReferenceHover["kind"],
			phase: "enter" | "leave",
			id: string,
			anchor: HTMLElement,
		) => {
			if (phase === "enter") {
				if (hoverCloseTimer.current != null) {
					window.clearTimeout(hoverCloseTimer.current);
					hoverCloseTimer.current = null;
				}
				const next = { kind, id, anchor };
				pendingHoverRef.current = next;
				const current = referenceHoverRef.current;
				if (current?.kind === kind && current.id === id) {
					if (current.anchor !== anchor) setReferenceHover(next);
					return;
				}
				// A move between chips keeps the timer already running and opens
				// whichever reference the pointer settled on.
				if (hoverOpenTimer.current != null) return;
				hoverOpenTimer.current = window.setTimeout(() => {
					hoverOpenTimer.current = null;
					const pending = pendingHoverRef.current;
					if (pending) setReferenceHover(pending);
				}, 150);
				return;
			}
			const pending = pendingHoverRef.current;
			if (pending?.kind === kind && pending.id === id) {
				pendingHoverRef.current = null;
			}
			if (hoverOpenTimer.current != null && pendingHoverRef.current == null) {
				window.clearTimeout(hoverOpenTimer.current);
				hoverOpenTimer.current = null;
			}
			if (hoverCloseTimer.current != null) {
				window.clearTimeout(hoverCloseTimer.current);
			}
			hoverCloseTimer.current = window.setTimeout(() => {
				hoverCloseTimer.current = null;
				pendingHoverRef.current = null;
				setReferenceHover(null);
			}, 180);
		},
		[],
	);
	const holdReferenceHover = useCallback(() => {
		if (hoverCloseTimer.current != null) {
			window.clearTimeout(hoverCloseTimer.current);
			hoverCloseTimer.current = null;
		}
	}, []);
	const releaseReferenceHover = useCallback(() => {
		clearHoverTimers();
		pendingHoverRef.current = null;
		setReferenceHover(null);
	}, [clearHoverTimers]);
	useEffect(() => clearHoverTimers, [clearHoverTimers]);
	const selectionHover: SelectionHoverAnchor | null =
		referenceHover?.kind === "selection" ? referenceHover : null;
	const visualHover = referenceHover?.kind === "visual" ? referenceHover : null;
	const plazaHover = referenceHover?.kind === "plaza" ? referenceHover : null;
	const hoveredVisual = visualHover
		? (visualDrafts.find((draft) => draft.id === visualHover.id) ?? null)
		: null;
	useEffect(() => {
		if (visualHover && !hoveredVisual) releaseReferenceHover();
	}, [hoveredVisual, releaseReferenceHover, visualHover]);
	// Backspace / drafting can drop the chip without a pointer leave.
	const plazaPathAlive = plazaHover
		? extractMentionPaths(composerText).includes(plazaHover.id)
		: true;
	useEffect(() => {
		if (!plazaPathAlive) releaseReferenceHover();
	}, [plazaPathAlive, releaseReferenceHover]);
	const {
		shellRef,
		isFileDragOver,
		onFileDragEnter,
		onFileDragLeave,
		onFileDragOver,
		onFileDropHighlightEnd,
	} = useComposerFileDrag();

	return (
		<div
			className={cn(
				"mx-auto flex w-full max-w-[35rem] shrink-0 flex-col pb-3",
				wide ? "px-5 lg:px-10" : "px-3",
				compact ? "gap-1 pt-2" : "gap-2 pt-3",
			)}
		>
			{hasQueuedMessages ? (
				<ComposerQueue
					compact={compact}
					messageQueue={props.messageQueue}
					onRemoveQueuedMessage={props.onRemoveQueuedMessage}
					onUpdateQueuedMessage={props.onUpdateQueuedMessage}
					canSteer={props.canSteerCurrentRun}
					steering={props.steering}
					onSteerQueued={props.onSteerQueued}
					passiveFilePath={props.currentFilePath}
				/>
			) : null}
			{props.permissionRequest ? (
				<ComposerPermission
					key={props.permissionRequest.requestId}
					request={props.permissionRequest}
					onDismiss={() => {
						if (props.permissionRequest)
							props.onPermissionDismiss(props.permissionRequest.requestId);
					}}
				/>
			) : null}
			<div
				hidden={props.permissionRequest !== null}
				ref={shellRef}
				data-composer-drop-shell
				className={cn(
					"relative min-h-0 flex-col gap-1.5 overflow-hidden",
					!props.permissionRequest && "flex",
				)}
				style={
					heightPx == null
						? undefined
						: ({ "--agent-composer-cap": `${heightPx}px` } as CSSProperties)
				}
			>
				{visualHover && hoveredVisual ? (
					<VisualReferenceCard
						draft={hoveredVisual}
						index={
							annotationOrdinal(composerText, "visual", hoveredVisual.id) ??
							visualDrafts.findIndex((draft) => draft.id === hoveredVisual.id) +
								1
						}
						anchor={visualHover.anchor}
						onHoverHold={holdReferenceHover}
						onHoverRelease={releaseReferenceHover}
						onRemove={props.onRemoveVisualDraft}
					/>
				) : null}
				{plazaHover ? (
					<FeedReferenceCard
						path={plazaHover.id}
						anchor={plazaHover.anchor}
						onHoverHold={holdReferenceHover}
						onHoverRelease={releaseReferenceHover}
						onRemove={props.onRemoveContextPath}
					/>
				) : null}
				<div className="relative min-h-0">
					<PromptInput
						className="w-full"
						inputGroupClassName={cn(
							"!flex min-h-0 !flex-col overflow-hidden rounded-xl border border-foreground/20 bg-background shadow-none transition-[background-color,box-shadow,border-color] duration-150",
							"max-h-[var(--agent-composer-cap,16rem)]",
							fillHeight && heightPx != null && "h-[var(--agent-composer-cap)]",
							// Keep the same surface while any child is disabled or a run is
							// in progress — never dim / recolor the composer for "processing".
							"has-disabled:bg-transparent has-disabled:opacity-100 dark:has-disabled:bg-input/30 dark:bg-background",
							// No focus ring / border flash while typing.
							"has-[[data-slot=input-group-control]:focus-visible]:border-input has-[[data-slot=input-group-control]:focus-visible]:ring-0",
							isFileDragOver &&
								"border-primary/55 bg-primary/5 shadow-[inset_0_0_0_1px] shadow-primary/25 ring-2 ring-primary/35 dark:bg-primary/5",
						)}
						accept={COMPOSER_IMAGE_ACCEPT}
						multiple
						maxFiles={COMPOSER_IMAGE_MAX_FILES}
						maxFileSize={COMPOSER_IMAGE_MAX_BYTES}
						onError={(err) => {
							if (err.code === "accept") {
								notifyError(t("composer.imageAcceptError"));
								return;
							}
							notifyError(err.message);
						}}
						onDragEnter={onFileDragEnter}
						onDragLeave={onFileDragLeave}
						onDragOver={onFileDragOver}
						onDrop={onFileDropHighlightEnd}
						onSubmit={async ({ files }) => {
							if (unavailable) return;
							const images = fileUiPartsToPromptImages(files);
							// Prefer controlled draft (includes inline token markers).
							await onSubmit(composerText, images.length ? images : undefined);
						}}
					>
						<PublishHandoffImages />
						<SeedHandoffImages />
						<ComposerAnnotations
							value={composerText}
							onChange={onComposerTextChange}
							hover={selectionHover}
							onHoverHold={holdReferenceHover}
							onHoverRelease={releaseReferenceHover}
						/>
						<PromptInputBody>
							<Popover
								open={composerMenuOpen}
								modal={false}
								onOpenChange={(open) => {
									if (!open) onDismissComposerMenu();
								}}
							>
								<PopoverAnchor asChild>
									<ComposerDropTarget
										className={cn(
											"relative flex w-full flex-col px-3 pt-2",
											!compact && "min-h-0 flex-1",
										)}
										onVaultPathDragOver={onComposerDragOver}
										onVaultPathDrop={onComposerDrop}
									>
										<div className="flex max-h-12 shrink-0 flex-wrap items-center gap-1 overflow-y-auto empty:hidden">
											<ComposerContextChips
												currentFilePath={props.currentFilePath}
												currentFileLabel={props.currentFileLabel}
												mentionChipPaths={[]}
												directoryPathSet={props.directoryPathSet}
												paperPathSet={props.paperPathSet}
												labelForPath={props.labelForPath}
												onRemoveContextPath={props.onRemoveContextPath}
											/>
											<ComposerImageAttachments compact={compact} />
											{props.selectedSkills.map((skill) => (
												<button
													key={skill.id}
													type="button"
													data-ui-action={`agent.composer.removeSkill.${skill.id}`}
													aria-label={t("composer.removeSkill", {
														skill: skill.name,
													})}
													title={[
														skill.description,
														skill.source
															? t(`composer.skillSource.${skill.source}`)
															: "",
													]
														.filter(Boolean)
														.join(" · ")}
													onClick={() => props.onRemoveSkill(skill.id)}
													className="flex h-6 max-w-full items-center gap-1 rounded-full bg-muted/55 px-1.5 text-xs hover:bg-muted"
												>
													<Sparkles className="size-3 shrink-0" aria-hidden />
													<span className="truncate">{skill.name}</span>
													<X
														className="size-3 shrink-0 text-muted-foreground"
														aria-hidden
													/>
												</button>
											))}
											{selections.length ? (
												<span className="inline-flex h-6 items-center gap-1 rounded-full bg-muted/55 px-1.5 text-xs">
													<Quote className="size-3" aria-hidden />{" "}
													{t("composer.selectionCount", {
														count: selections.length,
													})}
												</span>
											) : null}
										</div>
										{/* The three menus stay in this Popover subtree on purpose — PopoverContent needs its context. */}
										{showMentionMenu ? (
											<ComposerMentionMenu
												mentionBrowseRoot={props.mentionBrowseRoot}
												mentionOptions={props.mentionOptions}
												recentMentionPaths={props.recentMentionPaths}
												mentionSessions={props.mentionSessions}
												mentionActiveIndex={mentionActiveIndex}
												mentionCandidates={props.mentionCandidates}
												directoryPathSet={props.directoryPathSet}
												paperPathSet={props.paperPathSet}
												labelForPath={props.labelForPath}
												onLeaveMentionFolder={props.onLeaveMentionFolder}
												onEnterMentionFolder={props.onEnterMentionFolder}
												onAttachMention={props.onAttachMention}
												onMentionActiveIndexChange={
													props.onMentionActiveIndexChange
												}
											/>
										) : null}
										{showSkillMenu ? (
											<ComposerSkillMenu
												skillOptions={props.skillOptions}
												skillActiveIndex={skillActiveIndex}
												onAttachSkill={props.onAttachSkill}
												onSkillActiveIndexChange={
													props.onSkillActiveIndexChange
												}
											/>
										) : null}
										{showSlashMenu ? (
											<ComposerSlashMenu
												slashOptions={props.slashOptions}
												slashActiveIndex={slashActiveIndex}
												onAttachSlashCommand={props.onAttachSlashCommand}
												onSlashActiveIndexChange={
													props.onSlashActiveIndexChange
												}
											/>
										) : null}
										<ComposerInlineInput
											ref={props.composerInputRef}
											autoFocus={Boolean(autoFocus)}
											compact={compact}
											value={composerText}
											onValueChange={onComposerTextChange}
											onKeyDown={onComposerKeyDown}
											disabled={switching || unavailable}
											labelForPath={props.labelForPath}
											visualDrafts={visualDrafts}
											onSelectionPointer={(phase, id, anchor) =>
												onReferencePointer("selection", phase, id, anchor)
											}
											onVisualPointer={(phase, id, anchor) =>
												onReferencePointer("visual", phase, id, anchor)
											}
											onOpenMention={openMentionTarget}
											onPlazaFeedPointer={(phase, path, anchor) =>
												onReferencePointer("plaza", phase, path, anchor)
											}
											skillLabel={(skillId) =>
												props.selectedSkills.find((s) => s.id === skillId)
													?.name ??
												props.skillOptions.find((s) => s.id === skillId)
													?.name ??
												skillId
											}
											aria-expanded={
												showMentionMenu || showSkillMenu || showSlashMenu
											}
											aria-autocomplete="list"
											aria-controls={
												showMentionMenu
													? "agent-mention-menu"
													: showSkillMenu
														? "agent-skill-menu"
														: showSlashMenu
															? "agent-slash-menu"
															: undefined
											}
											aria-activedescendant={
												showMentionMenu
													? `agent-mention-option-${mentionActiveIndex}`
													: showSkillMenu
														? `agent-skill-option-${skillActiveIndex}`
														: showSlashMenu
															? `agent-slash-option-${slashActiveIndex}`
															: undefined
											}
											placeholder={
												unavailable
													? t("bridge.composerPlaceholder")
													: activeTabIsRunning
														? ""
														: reviewing
															? tSidebar("writing.review.placeholder")
															: t("composer.placeholder")
											}
										/>
									</ComposerDropTarget>
								</PopoverAnchor>
							</Popover>
						</PromptInputBody>
						<PromptInputFooter className="@container/composer shrink-0 flex-nowrap items-center gap-1 px-2 pb-2">
							<PromptInputTools className="min-w-0 flex-1 flex-nowrap gap-1">
								<ComposerAddMenu
									disabled={switching || unavailable}
									onReference={(trigger) => {
										const prefix =
											composerText && !/\s$/.test(composerText) ? " " : "";
										props.composerInputRef.current?.insertAtCursor(
											prefix + trigger,
											true,
										);
									}}
									onDiagnostic={
										texRoot && texPath
											? () => {
													const diagnostic = currentTexError(
														texPath,
														texRoot,
														tSidebar("fileTree.compileFailed"),
													);
													if (!diagnostic) {
														logger.warn(
															"composer diagnostic: no error to attach",
															{
																texPath,
															},
														);
														notifyError(t("composer.noDiagnostic"));
														return;
													}
													const selection = createSelectionContext({
														text: diagnostic.message,
														sourcePath: diagnostic.sourcePath,
														origin: "markdown",
														lineFrom: diagnostic.line,
														lineTo: diagnostic.line,
													});
													if (selection) pinSelection(selection);
												}
											: undefined
									}
								/>
								{props.config}
								<ComposerPermissionMode />
								<ComposerWorkingDir />
								{!compact ? (
									<ComposerToolbar activeUsage={props.activeUsage} />
								) : null}
							</PromptInputTools>
							<div className="ml-auto flex shrink-0 items-center gap-1">
								{props.onSteer ? (
									<ComposerSteerControl
										canSteerRun={Boolean(props.canSteerCurrentRun)}
										composerText={composerText}
										hasMentionedPaths={props.mentionChipPaths.length > 0}
										hasSelectedSkills={props.selectedSkills.length > 0}
										hasVisualDrafts={hasVisualDrafts}
										isAcpCommand={false}
										steering={Boolean(props.steering)}
										onSteer={props.onSteer}
									/>
								) : null}
								<ComposerSubmitControl
									canSubmitBase={canSubmitBase}
									switching={switching}
									unavailable={unavailable}
									submitting={submitting}
									activeTabIsRunning={activeTabIsRunning}
									className="ml-0 self-auto"
									onCancelRun={onCancelRun}
								/>
							</div>
						</PromptInputFooter>
					</PromptInput>
					{isFileDragOver ? (
						<div
							className={cn(
								"pointer-events-none absolute inset-0 z-20 flex items-center justify-center rounded-xl",
								"border-2 border-primary/50 border-dashed bg-primary/10 backdrop-blur-[1px]",
							)}
							aria-hidden
						>
							<div className="flex items-center gap-2 rounded-full border border-primary/25 bg-background/90 px-3 py-1.5 text-primary text-xs font-medium shadow-raised">
								<ImageIcon className="size-3.5 shrink-0" />
								<span>{t("composer.dropImageHint")}</span>
							</div>
						</div>
					) : null}
				</div>
			</div>
		</div>
	);
}
