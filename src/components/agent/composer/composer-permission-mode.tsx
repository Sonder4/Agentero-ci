import { ShieldCheck, ShieldOff, ShieldQuestion } from "lucide-react";
import { useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { PromptInputButton } from "@/components/agent/composer/prompt-input";
import {
	DropdownMenu,
	DropdownMenuContent,
	DropdownMenuLabel,
	DropdownMenuRadioGroup,
	DropdownMenuRadioItem,
	DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { cn } from "@/lib/core/utils";
import {
	cycleAgentPermissionMode,
	PERMISSION_MODES,
	setAgentPermissionMode,
} from "@/lib/settings/agent-permission";
import { settingsStore } from "@/lib/settings/react-store";
import {
	formatShortcut,
	getShortcut,
	resolveShortcutId,
} from "@/lib/shell/shortcuts";

const ICONS = { restricted: ShieldCheck, ask: ShieldQuestion, auto: ShieldOff };

export function ComposerPermissionMode() {
	const { t } = useTranslation("settings");
	const mode = useStore(settingsStore, (state) => state.agentPermissionMode);
	const trigger = useRef<HTMLButtonElement>(null);
	const Icon = ICONS[mode];
	const label = `${t("agent.permission.label")}: ${t(`agent.permission.${mode}.label`)}`;
	const binding = getShortcut("cycleAgentPermission");
	const shortcut = binding ? formatShortcut(binding) : "";
	useEffect(() => {
		// Pop-out composers do not mount the main window's global shortcut handler.
		const win = trigger.current?.ownerDocument.defaultView;
		if (!win) return;
		const onKeyDown = (event: KeyboardEvent) => {
			if (event.defaultPrevented || event.repeat || event.isComposing) return;
			const input = win.document.activeElement;
			if (!input?.matches("[data-agent-composer-input][contenteditable=true]"))
				return;
			if (input.closest("form") !== trigger.current?.closest("form")) return;
			if (
				resolveShortcutId(event, { settingsOpen: false }) !==
				"cycleAgentPermission"
			)
				return;
			event.preventDefault();
			cycleAgentPermissionMode();
		};
		win.addEventListener("keydown", onKeyDown);
		return () => win.removeEventListener("keydown", onKeyDown);
	}, []);
	return (
		<DropdownMenu>
			<DropdownMenuTrigger asChild>
				<PromptInputButton
					ref={trigger}
					type="button"
					data-ui-action="agent.composer.permission"
					aria-label={label}
					title={shortcut ? `${label} · ${shortcut}` : label}
					className={cn(
						"h-7 shrink-0 gap-1 rounded-full bg-muted/50 px-2 text-xs text-muted-foreground",
						mode === "auto" &&
							"bg-warning/15 text-warning hover:bg-warning/25 hover:text-warning",
					)}
				>
					<Icon className="size-3.5 shrink-0" aria-hidden />
					<span className="hidden @min-[24rem]/composer:inline">
						{t(`agent.permission.${mode}.short`)}
					</span>
					<span className="sr-only" aria-live="polite">
						{label}
					</span>
				</PromptInputButton>
			</DropdownMenuTrigger>
			<DropdownMenuContent
				side="top"
				align="start"
				className="w-72 max-w-[calc(100vw-1rem)]"
				aria-label={t("agent.permission.label")}
			>
				<DropdownMenuLabel>{t("agent.permission.label")}</DropdownMenuLabel>
				<DropdownMenuRadioGroup
					value={mode}
					onValueChange={setAgentPermissionMode}
				>
					{PERMISSION_MODES.map((value) => {
						const ModeIcon = ICONS[value];
						return (
							<DropdownMenuRadioItem
								key={value}
								value={value}
								data-ui-action={`agent.composer.permission.${value}`}
								aria-label={t(`agent.permission.${value}.label`)}
								className={cn(
									"items-start",
									value === "auto" &&
										"text-warning focus:bg-warning/15 focus:text-warning focus:**:text-warning",
								)}
							>
								<ModeIcon className="mt-0.5 size-4" aria-hidden />
								<span className="min-w-0">
									<span className="block">
										{t(`agent.permission.${value}.label`)}
									</span>
									<span className="block text-xs leading-snug text-muted-foreground">
										{t(`agent.permission.${value}.description`)}
									</span>
								</span>
							</DropdownMenuRadioItem>
						);
					})}
				</DropdownMenuRadioGroup>
				<p className="px-2 py-1.5 text-xs leading-snug text-muted-foreground">
					{t("agent.permission.scope")}
				</p>
			</DropdownMenuContent>
		</DropdownMenu>
	);
}
