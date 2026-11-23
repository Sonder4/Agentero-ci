import { Check, ChevronDown, Star } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { PromptInputButton } from "@/components/agent/composer/prompt-input";
import {
	ModelSelectorEmpty,
	ModelSelectorGroup,
	ModelSelectorInput,
	ModelSelectorItem,
	ModelSelectorList,
} from "@/components/agent/elements/model-selector";
import type { GroupedModel } from "@/components/agent/hooks/use-agent-config";
import { Command } from "@/components/ui/command";
import {
	Popover,
	PopoverContent,
	PopoverTrigger,
} from "@/components/ui/popover";
import {
	Select,
	SelectContent,
	SelectItem,
	SelectTrigger,
	SelectValue,
} from "@/components/ui/select";
import type {
	AgentEffortChoice,
	AgentModeChoice,
	AgentModelChoice,
} from "@/lib/agent";
import type { AgentOption } from "@/lib/agent/chat-state";
import { cn } from "@/lib/core/utils";
import {
	PERMISSION_MODES,
	setAgentPermissionMode,
} from "@/lib/settings/agent-permission";
import { settingsStore } from "@/lib/settings/react-store";

export function ComposerModelSelector({
	agentOptions,
	activeAgent,
	agentSwitchDisabled,
	onPickAgent,
	onOpenAgentSettings,
	collaborationOptions,
	collaborationModeId,
	onPickCollaborationMode,
	fastAvailable,
	fastEnabled,
	onToggleFast,
	open,
	onOpenChange,
	models,
	groupedModels,
	modelId,
	selectedModelName,
	favoriteIds,
	warming,
	onPickModel,
	onToggleFavorite,
	effortOptions,
	reasoningEffort,
	onReasoningEffortChange,
}: {
	agentOptions: AgentOption[];
	activeAgent?: AgentOption | null;
	agentSwitchDisabled: boolean;
	onPickAgent: (option: AgentOption) => void;
	onOpenAgentSettings?: () => void;
	collaborationOptions: AgentModeChoice[];
	collaborationModeId: string | null;
	onPickCollaborationMode: (id: string) => void;
	fastAvailable: boolean;
	fastEnabled: boolean;
	onToggleFast: () => void;
	open: boolean;
	onOpenChange: (open: boolean) => void;
	models: AgentModelChoice[];
	groupedModels: GroupedModel[];
	modelId: string | null;
	selectedModelName: string | null;
	favoriteIds: string[];
	warming: boolean;
	onPickModel: (id: string) => void;
	onToggleFavorite: (id: string) => void;
	effortOptions: AgentEffortChoice[];
	reasoningEffort: string | null;
	onReasoningEffortChange: (id: string) => void;
}) {
	const { t } = useTranslation(["agent", "settings"]);
	const permissionMode = useStore(settingsStore, (s) => s.agentPermissionMode);
	const searchRef = useRef<HTMLInputElement>(null);
	const selectedItemRef = useRef<HTMLDivElement>(null);
	const [pendingLocate, setPendingLocate] = useState<string | null>(null);
	const [highlightedModelId, setHighlightedModelId] = useState<string | null>(
		null,
	);
	/** Controlled search so free-form / third-party model ids can be entered (#216). */
	const [modelQuery, setModelQuery] = useState("");
	const customModelId = modelQuery.trim();
	const canUseCustomModel =
		customModelId.length > 0 &&
		!models.some(
			(m) =>
				m.id === customModelId ||
				m.name.trim().toLowerCase() === customModelId.toLowerCase(),
		);

	const canLocate = Boolean(
		modelId &&
			groupedModels.some(
				(group) =>
					!group.isFavorites &&
					group.items.some((model) => model.id === modelId),
			),
	);

	useEffect(() => {
		if (!open || modelQuery || !pendingLocate) return;
		// Wait for cmdk to restore rows after clearing a filter.
		const frame = requestAnimationFrame(() => {
			selectedItemRef.current?.scrollIntoView({
				block: "center",
				behavior: window.matchMedia("(prefers-reduced-motion: reduce)").matches
					? "instant"
					: "smooth",
			});
			setHighlightedModelId(pendingLocate);
			setPendingLocate(null);
		});
		return () => cancelAnimationFrame(frame);
	}, [open, modelQuery, pendingLocate]);

	useEffect(() => {
		if (!highlightedModelId) return;
		const timer = setTimeout(() => setHighlightedModelId(null), 1200);
		return () => clearTimeout(timer);
	}, [highlightedModelId]);

	return (
		<Popover
			open={open}
			onOpenChange={(next) => {
				onOpenChange(next);
				if (!next) {
					setModelQuery("");
					setPendingLocate(null);
					setHighlightedModelId(null);
				}
			}}
		>
			<PopoverTrigger asChild>
				<PromptInputButton
					type="button"
					data-ui-action="agent.composer.modelPill"
					aria-label={t("composer.configuration")}
					title={t("composer.configuration")}
					className="h-7 min-w-0 max-w-full shrink gap-1 rounded-full bg-muted/50 px-2 text-muted-foreground text-xs"
				>
					<span className="truncate">
						{activeAgent?.name ?? t("defaultName")}
						{selectedModelName ? ` · ${selectedModelName}` : ""}
					</span>
					<ChevronDown className="size-3 shrink-0" aria-hidden />
				</PromptInputButton>
			</PopoverTrigger>
			<PopoverContent
				side="top"
				align="start"
				collisionPadding={8}
				aria-label={t("composer.configuration")}
				className="w-[min(20rem,calc(100vw-1rem))] max-h-[min(30rem,var(--radix-popover-content-available-height))] overflow-auto rounded-xl p-2"
				onOpenAutoFocus={(event) => {
					event.preventDefault();
					searchRef.current?.focus();
				}}
			>
				<div className="grid grid-cols-2 gap-2 p-1 text-muted-foreground text-xs">
					<ConfigChoice
						label={t("agentMenu.title")}
						action="agent.composer.config.agent"
						value={activeAgent?.key}
						disabled={agentSwitchDisabled || agentOptions.length === 0}
						choices={agentOptions.map((option) => ({
							id: option.key,
							name: option.repairRequired
								? `${option.name} · ${t("acpStatus.needsRepair")}`
								: option.name,
						}))}
						onChange={(id) => {
							const option = agentOptions.find(
								(candidate) => candidate.key === id,
							);
							if (option) onPickAgent(option);
						}}
					/>
					<ConfigChoice
						label={t("settings:agent.permission.label")}
						action="agent.composer.config.permission"
						value={permissionMode}
						choices={PERMISSION_MODES.map((mode) => ({
							id: mode,
							name: t(`settings:agent.permission.${mode}.label`),
						}))}
						onChange={setAgentPermissionMode}
					/>
					{collaborationOptions.length ? (
						<ConfigChoice
							label={t("composer.collaboration.label")}
							action="agent.composer.config.collaboration"
							value={collaborationModeId ?? undefined}
							disabled={warming}
							choices={collaborationOptions}
							onChange={onPickCollaborationMode}
						/>
					) : null}
					{fastAvailable ? (
						<button
							type="button"
							aria-pressed={fastEnabled}
							data-ui-action="agent.composer.config.fast"
							className="rounded-md px-2 py-1 text-left hover:bg-muted aria-pressed:bg-muted aria-pressed:text-foreground"
							onClick={onToggleFast}
						>
							{t("composer.fastToggle")}
						</button>
					) : null}
				</div>
				<div className="flex items-center gap-2">
					{canLocate ? (
						<button
							type="button"
							data-ui-action="agent.composer.config.locateModel"
							aria-label={t("models.locateCurrent")}
							className="min-w-0 truncate rounded-md px-2 py-1 text-left text-muted-foreground text-xs hover:bg-muted"
							onClick={() => {
								setModelQuery("");
								setPendingLocate(modelId);
							}}
						>
							{selectedModelName ?? modelId}
						</button>
					) : (
						<span className="min-w-0 truncate px-2 text-muted-foreground text-xs">
							{selectedModelName ?? modelId ?? t("models.button")}
						</span>
					)}
					{effortOptions.length ? (
						<ConfigChoice
							label={t("composer.effort.label")}
							action="agent.composer.config.effort"
							value={reasoningEffort ?? undefined}
							disabled={warming}
							choices={effortOptions}
							hideLabel
							onChange={onReasoningEffortChange}
						/>
					) : null}
				</div>
				<Command
					aria-label={t("models.button")}
					defaultValue={
						modelId
							? `${models.find((model) => model.id === modelId)?.name ?? modelId} ${modelId}`
							: undefined
					}
				>
					<ModelSelectorInput
						ref={searchRef}
						value={modelQuery}
						onValueChange={setModelQuery}
						aria-label={t("models.searchOrCustomPlaceholder")}
						data-ui-action="agent.composer.config.modelSearch"
						placeholder={t("models.searchOrCustomPlaceholder")}
					/>
					<ModelSelectorList className="max-h-[min(16rem,45dvh)]">
						{canUseCustomModel ? (
							<ModelSelectorGroup heading={t("models.customGroup")}>
								<ModelSelectorItem
									data-ui-action="agent.composer.config.customModel"
									value={customModelId}
									onSelect={() => onPickModel(customModelId)}
								>
									<span className="flex-1 truncate">
										{t("models.useCustom", { id: customModelId })}
									</span>
								</ModelSelectorItem>
							</ModelSelectorGroup>
						) : null}
						{models.length === 0 && modelId ? (
							<ModelSelectorGroup heading={t("models.defaultGroup")}>
								<ModelSelectorItem
									data-checked="true"
									aria-checked="true"
									data-ui-action={`agent.composer.config.model.${modelId}`}
									value={modelId}
									onSelect={() => onPickModel(modelId)}
								>
									<Check className="size-3 shrink-0" aria-hidden />
									<span className="flex-1 truncate">{modelId}</span>
								</ModelSelectorItem>
							</ModelSelectorGroup>
						) : null}
						{groupedModels.map((group) => (
							<ModelSelectorGroup key={group.id} heading={group.heading}>
								{group.items.map((model) => {
									const favorited = favoriteIds.includes(model.id);
									const selected = modelId === model.id;
									return (
										<ModelSelectorItem
											key={`${group.id}-${model.id}`}
											ref={
												selected && !group.isFavorites
													? selectedItemRef
													: undefined
											}
											data-checked={selected}
											aria-checked={selected}
											data-ui-action={`agent.composer.config.model.${group.isFavorites ? "favorite." : ""}${model.id}`}
											value={`${model.name} ${model.id}${
												group.isFavorites ? "\u200b" : ""
											}`}
											onSelect={() => onPickModel(model.id)}
											className={cn(
												highlightedModelId === model.id &&
													!group.isFavorites &&
													"ring-2 ring-inset ring-primary/50",
												selected &&
													"bg-accent font-medium text-accent-foreground data-selected:bg-accent",
											)}
										>
											{selected ? (
												<Check className="size-3 shrink-0" aria-hidden />
											) : null}
											<span className="flex-1 truncate">{model.name}</span>
											<button
												type="button"
												data-ui-action={`agent.composer.config.favorite.${group.isFavorites ? "favorite." : ""}${model.id}`}
												aria-label={
													favorited
														? t("models.removeFromFavorites")
														: t("models.addToFavorites")
												}
												title={
													favorited
														? t("models.removeFromFavorites")
														: t("models.addToFavorites")
												}
												className={cn(
													"rounded p-0.5 text-muted-foreground transition hover:text-foreground",
													favorited
														? "opacity-100"
														: "opacity-0 group-hover/command-item:opacity-100 group-data-selected/command-item:opacity-100",
												)}
												onClick={(e) => {
													e.stopPropagation();
													e.preventDefault();
													onToggleFavorite(model.id);
												}}
												onPointerDown={(e) => e.stopPropagation()}
												onMouseDown={(e) => e.stopPropagation()}
											>
												<Star
													className={cn(
														"size-3.5",
														favorited && "fill-current text-amber-500",
													)}
												/>
											</button>
										</ModelSelectorItem>
									);
								})}
							</ModelSelectorGroup>
						))}
						<ModelSelectorEmpty>
							{canUseCustomModel || modelId
								? null
								: models.length === 0
									? t("models.emptyNoneCustom")
									: t("models.emptyNoMatch")}
						</ModelSelectorEmpty>
					</ModelSelectorList>
				</Command>
				{onOpenAgentSettings ? (
					<button
						type="button"
						data-ui-action="agent.composer.config.settings"
						className="w-fit px-2 py-1 text-left text-muted-foreground text-xs hover:text-foreground hover:underline"
						onClick={() => {
							onOpenChange(false);
							onOpenAgentSettings();
						}}
					>
						{t("agentMenu.openSettings")}
					</button>
				) : null}
			</PopoverContent>
		</Popover>
	);
}

function ConfigChoice({
	label,
	action,
	value,
	disabled,
	choices,
	hideLabel,
	onChange,
}: {
	label: string;
	action: string;
	value?: string;
	disabled?: boolean;
	choices: { id: string; name: string }[];
	hideLabel?: boolean;
	onChange: (id: string) => void;
}) {
	return (
		<div className="min-w-0">
			{hideLabel ? null : <div className="truncate px-1">{label}</div>}
			<Select value={value ?? ""} disabled={disabled} onValueChange={onChange}>
				<SelectTrigger
					size="sm"
					aria-label={label}
					data-ui-action={action}
					className="w-full border-0 bg-muted/60 px-2"
				>
					<SelectValue placeholder={label} />
				</SelectTrigger>
				<SelectContent position="popper">
					{choices.map((choice) => (
						<SelectItem
							key={choice.id}
							value={choice.id}
							data-ui-action={`${action}.${choice.id}`}
						>
							{choice.name || choice.id}
						</SelectItem>
					))}
				</SelectContent>
			</Select>
		</div>
	);
}
