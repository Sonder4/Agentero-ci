import { ChevronLeft, ChevronRight, MessageCircle } from "lucide-react";
import { useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import { COMPOSER_MENU_SURFACE } from "@/components/agent/composer/composer-menu-surface";
import { ContextPathIcon } from "@/components/agent/context-path-icon";
import { PopoverContent } from "@/components/ui/popover";
import {
	Tooltip,
	TooltipContent,
	TooltipTrigger,
} from "@/components/ui/tooltip";
import type { ChatSessionHistoryItem } from "@/lib/agent/chat-state";
import { mentionPathHasChildren } from "@/lib/agent/mention";
import { lookupPlazaMention } from "@/lib/agent/plaza-mention";
import { cn } from "@/lib/core/utils";

/** Must render inside the composer `Popover` subtree — `PopoverContent` needs its context. */
export function ComposerMentionMenu({
	mentionBrowseRoot,
	mentionOptions,
	recentMentionPaths,
	mentionSessions,
	mentionActiveIndex,
	mentionCandidates,
	directoryPathSet,
	paperPathSet,
	labelForPath,
	onLeaveMentionFolder,
	onEnterMentionFolder,
	onAttachMention,
	onMentionActiveIndexChange,
}: {
	mentionBrowseRoot: string | null;
	mentionOptions: string[];
	recentMentionPaths: string[];
	mentionSessions: ReadonlyMap<string, ChatSessionHistoryItem>;
	mentionActiveIndex: number;
	mentionCandidates: string[];
	directoryPathSet: ReadonlySet<string>;
	paperPathSet: ReadonlySet<string>;
	labelForPath: (path: string) => string;
	onLeaveMentionFolder: () => void;
	onEnterMentionFolder: (path: string) => void;
	onAttachMention: (path: string) => void;
	onMentionActiveIndexChange: (index: number) => void;
}) {
	const { t } = useTranslation("agent");
	const menuRef = useRef<HTMLDivElement>(null);
	useEffect(() => {
		const active = menuRef.current?.querySelector(
			`#agent-mention-option-${mentionActiveIndex}`,
		);
		active?.scrollIntoView({ block: "nearest" });
	}, [mentionActiveIndex]);
	const groups = {
		recent: t("composer.groups.recent"),
		files: t("composer.groups.files"),
		plaza: t("composer.groups.plaza"),
		sessions: t("composer.groups.sessions"),
	};
	const rows = mentionOptions.map((path, index) => ({
		path,
		index,
		group:
			!mentionBrowseRoot && recentMentionPaths.includes(path)
				? groups.recent
				: mentionSessions.has(path)
					? groups.sessions
					: lookupPlazaMention(path)
						? groups.plaza
						: groups.files,
	}));
	return (
		<PopoverContent
			ref={menuRef}
			id="agent-mention-menu"
			role="listbox"
			side="top"
			align="start"
			sideOffset={8}
			onOpenAutoFocus={(event) => event.preventDefault()}
			className={COMPOSER_MENU_SURFACE}
		>
			{mentionBrowseRoot ? (
				<div className="mb-0.5 flex items-center gap-0.5 border-border/60 border-b px-0.5 pb-1">
					<button
						type="button"
						data-ui-action="agent.mention.parent"
						className="inline-flex size-7 shrink-0 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-muted hover:text-foreground focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring"
						aria-label={t("composer.mentionBack")}
						title={t("composer.mentionBack")}
						onClick={onLeaveMentionFolder}
					>
						<ChevronLeft className="size-3.5" aria-hidden />
					</button>
					<span
						className="min-w-0 flex-1 truncate pr-1 text-muted-foreground text-xs"
						title={mentionBrowseRoot}
					>
						{labelForPath(mentionBrowseRoot)}
					</span>
				</div>
			) : null}
			{mentionOptions.length === 0 ? (
				<div className="px-2 py-2 text-muted-foreground text-xs">
					{t("composer.mentionEmptyFolder")}
				</div>
			) : (
				rows.map(({ path, index, group }) => {
					// Plaza rows: paper title as label, source name as the hint line.
					const plazaEntry = lookupPlazaMention(path);
					const session = mentionSessions.get(path);
					const label =
						session?.title || plazaEntry?.title.trim() || labelForPath(path);
					const hint = plazaEntry
						? plazaEntry.sourceLabel
						: !mentionBrowseRoot && label !== path && path.includes("/")
							? path
							: null;
					const rowTitle = session
						? `${label} · ${session.agentName}`
						: plazaEntry
							? `${plazaEntry.title} · ${plazaEntry.sourceLabel}`
							: path;
					const canEnter = mentionPathHasChildren(
						path,
						mentionCandidates,
						paperPathSet,
					);
					return (
						<div key={path}>
							{!mentionBrowseRoot && group !== rows[index - 1]?.group ? (
								<div
									role="presentation"
									className="px-2 pt-1.5 pb-0.5 text-muted-foreground text-xs"
								>
									{group}
								</div>
							) : null}
							<div
								className={cn(
									"flex h-9 w-full items-center gap-0.5 rounded-lg text-sm",
									mentionActiveIndex === index
										? "bg-muted"
										: "hover:bg-muted/70",
								)}
							>
								<Tooltip>
									<TooltipTrigger asChild>
										<button
											type="button"
											id={`agent-mention-option-${index}`}
											role="option"
											data-ui-action={`agent.mention.select.${path}`}
											aria-selected={mentionActiveIndex === index}
											className="flex min-w-0 flex-1 items-center gap-2 rounded-md px-2 py-1.5 text-left focus-visible:outline-none"
											onMouseEnter={() => onMentionActiveIndexChange(index)}
											onClick={() => onAttachMention(path)}
										>
											{session ? (
												<MessageCircle
													className="size-3.5 shrink-0 text-muted-foreground"
													aria-hidden
												/>
											) : (
												<ContextPathIcon
													path={path}
													directoryPaths={directoryPathSet}
													paperPaths={paperPathSet}
												/>
											)}
											<span className="min-w-0 flex-1 truncate">
												<span className="block truncate" title={rowTitle}>
													{label}
												</span>
												{hint ? (
													<span
														className="block truncate text-caption text-muted-foreground"
														title={rowTitle}
													>
														{hint}
													</span>
												) : null}
											</span>
										</button>
									</TooltipTrigger>
									<TooltipContent side="left" className="max-w-64 break-all">
										{rowTitle}
									</TooltipContent>
								</Tooltip>
								{canEnter ? (
									<button
										type="button"
										data-ui-action={`agent.mention.expand.${path}`}
										tabIndex={-1}
										className="mr-0.5 inline-flex size-7 shrink-0 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-background/80 hover:text-foreground focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring"
										aria-label={t("composer.mentionEnterFolder", {
											name: label,
										})}
										title={t("composer.mentionEnterFolder", {
											name: label,
										})}
										onMouseEnter={() => onMentionActiveIndexChange(index)}
										onClick={(e) => {
											e.preventDefault();
											e.stopPropagation();
											onEnterMentionFolder(path);
										}}
									>
										<ChevronRight className="size-3.5" aria-hidden />
									</button>
								) : (
									<span className="mr-0.5 size-7 shrink-0" />
								)}
							</div>
						</div>
					);
				})
			)}
		</PopoverContent>
	);
}
