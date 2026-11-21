import { Sparkles } from "lucide-react";
import { useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import { cleanSkillDisplayName } from "@/components/agent/composer/composer-inline-dom";
import { COMPOSER_MENU_SURFACE } from "@/components/agent/composer/composer-menu-surface";
import { PopoverContent } from "@/components/ui/popover";
import type { AgentSkill } from "@/lib/agent";
import type { AcpCommand } from "@/lib/agent/slash-commands";
import { cn } from "@/lib/core/utils";

/** Both menus must render inside the composer `Popover` subtree — `PopoverContent` needs its context. */
export function ComposerSkillMenu({
	skillOptions,
	skillActiveIndex,
	onAttachSkill,
	onSkillActiveIndexChange,
}: {
	skillOptions: AgentSkill[];
	skillActiveIndex: number;
	onAttachSkill: (skill: AgentSkill) => void;
	onSkillActiveIndexChange: (index: number) => void;
}) {
	return (
		<PopoverContent
			id="agent-skill-menu"
			role="listbox"
			side="top"
			align="start"
			sideOffset={8}
			onOpenAutoFocus={(event) => event.preventDefault()}
			className={COMPOSER_MENU_SURFACE}
		>
			{skillOptions.map((skill, index) => (
				<button
					key={skill.id}
					id={`agent-skill-option-${index}`}
					type="button"
					role="option"
					data-ui-action={`agent.slash.select.skill:${skill.id}`}
					aria-selected={skillActiveIndex === index}
					className={cn(
						"flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-sm focus-visible:outline-none",
						skillActiveIndex === index ? "bg-muted" : "hover:bg-muted/70",
					)}
					onMouseEnter={() => onSkillActiveIndexChange(index)}
					onClick={() => onAttachSkill(skill)}
				>
					<Sparkles
						className="size-3.5 shrink-0 text-muted-foreground"
						aria-hidden
					/>
					<span className="min-w-0 flex-1 truncate">
						{cleanSkillDisplayName(skill.name)}
					</span>
					{skill.description ? (
						<span className="max-w-40 truncate text-muted-foreground text-xs">
							{skill.description}
						</span>
					) : null}
				</button>
			))}
		</PopoverContent>
	);
}

export function ComposerSlashMenu({
	slashOptions,
	slashActiveIndex,
	onAttachSlashCommand,
	onSlashActiveIndexChange,
}: {
	slashOptions: AcpCommand[];
	slashActiveIndex: number;
	onAttachSlashCommand: (command: AcpCommand) => void;
	onSlashActiveIndexChange: (index: number) => void;
}) {
	const { t } = useTranslation("agent");
	const menuRef = useRef<HTMLDivElement>(null);
	useEffect(() => {
		menuRef.current
			?.querySelector(`#agent-slash-option-${slashActiveIndex}`)
			?.scrollIntoView({ block: "nearest" });
	}, [slashActiveIndex]);
	const groupNames = {
		builtin: t("composer.groups.builtin"),
		command: t("composer.groups.commands"),
		skill: t("composer.groups.skills"),
	};
	return (
		<PopoverContent
			ref={menuRef}
			id="agent-slash-menu"
			role="listbox"
			side="top"
			align="start"
			sideOffset={8}
			onOpenAutoFocus={(event) => event.preventDefault()}
			className={COMPOSER_MENU_SURFACE}
		>
			{slashOptions.map((command, index) => {
				const isSkill = command.kind === "skill";
				const group = command.kind ?? "command";
				const description =
					command.disabledReason ||
					command.description ||
					t("composer.noCommandDescription");
				return (
					<div key={command.id}>
						{index === 0 ||
						group !== (slashOptions[index - 1]?.kind ?? "command") ? (
							<div
								role="presentation"
								className="px-2 pt-1.5 pb-0.5 text-muted-foreground text-xs"
							>
								{groupNames[group]}
							</div>
						) : null}
						<button
							id={`agent-slash-option-${index}`}
							type="button"
							role="option"
							aria-disabled={command.disabledReason ? true : undefined}
							data-ui-action={`agent.slash.select.${command.id}`}
							aria-description={description}
							aria-selected={slashActiveIndex === index}
							className={cn(
								"flex h-9 w-full items-center gap-2 rounded-lg px-2 text-left text-sm focus-visible:outline-none aria-disabled:opacity-50",
								slashActiveIndex === index ? "bg-muted" : "hover:bg-muted/70",
							)}
							onMouseEnter={() => onSlashActiveIndexChange(index)}
							onClick={() => onAttachSlashCommand(command)}
						>
							{isSkill ? (
								<Sparkles
									className="size-3.5 shrink-0 text-muted-foreground"
									aria-hidden
								/>
							) : (
								<span className="shrink-0 font-mono text-muted-foreground">
									{command.prefix}
								</span>
							)}
							<span className="flex min-w-0 flex-1 items-center truncate">
								<span className="shrink-0 whitespace-nowrap">
									{isSkill
										? cleanSkillDisplayName(command.title)
										: command.title}
								</span>
							</span>
							<span
								title={description}
								className="min-w-0 max-w-40 flex-1 truncate text-muted-foreground text-xs"
							>
								{description}
							</span>
						</button>
					</div>
				);
			})}
		</PopoverContent>
	);
}
