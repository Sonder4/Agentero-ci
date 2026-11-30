import {
	BookOpen,
	Check,
	ChevronDown,
	FileText,
	History,
	Library,
} from "lucide-react";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { AgentLogo } from "@/components/agent/agent-logo";
import type { MobileTab } from "@/components/mobile/mobile-nav";
import type { MobileReaderMode } from "@/components/mobile/types";
import { Button } from "@/components/ui/button";
import {
	DropdownMenu,
	DropdownMenuContent,
	DropdownMenuItem,
	DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import type { AgentTemplate } from "@/lib/agent";
import type { AgentDescriptor } from "@/lib/agent/api";
import { cn } from "@/lib/core/utils";

/**
 * Segmented control in the desktop Research / Writing switch style
 * (`WorkspaceModeSwitch`): muted track, raised selected segment, 12px labels.
 */
function Segmented<T extends string>({
	value,
	options,
	onChange,
	label,
}: {
	value: T;
	options: Array<{ id: T; label: string; icon: ReactNode }>;
	onChange: (value: T) => void;
	label: string;
}) {
	return (
		<div
			role="tablist"
			aria-label={label}
			className="grid shrink-0 auto-cols-fr grid-flow-col rounded-md bg-muted p-0.5"
		>
			{options.map((option) => {
				const selected = option.id === value;
				return (
					<button
						key={option.id}
						type="button"
						role="tab"
						aria-selected={selected}
						onClick={() => onChange(option.id)}
						className={cn(
							"flex h-8 min-w-0 items-center justify-center gap-1.5 rounded-[5px] px-2.5 font-medium text-xs outline-none transition-colors focus-visible:ring-2 focus-visible:ring-ring/50",
							selected
								? "bg-background text-foreground shadow-raised"
								: "text-muted-foreground active:text-foreground",
						)}
					>
						{option.icon}
						<span className="truncate">{option.label}</span>
					</button>
				);
			})}
		</div>
	);
}

/** Phone top-level Library / Agent switch (the rail takes over from `md` up). */
export function MobileTabSwitch({
	tab,
	onTab,
	agentTemplate,
}: {
	tab: MobileTab;
	onTab: (tab: MobileTab) => void;
	agentTemplate?: AgentTemplate | string | null;
}) {
	const { t } = useTranslation("mobile");
	return (
		<Segmented
			value={tab}
			onChange={onTab}
			label={t("tabs.navigation")}
			options={[
				{
					id: "library",
					label: t("tabs.library"),
					icon: <Library className="size-3.5 shrink-0" aria-hidden />,
				},
				{
					id: "agent",
					label: t("tabs.agent"),
					icon: (
						<AgentLogo
							template={agentTemplate}
							className="size-3.5"
							iconClassName="size-3.5"
							plain
						/>
					),
				},
			]}
		/>
	);
}

export function MobileReaderModeToggle({
	mode,
	onChange,
}: {
	mode: MobileReaderMode;
	onChange: (mode: MobileReaderMode) => void;
}) {
	const { t } = useTranslation("mobile");
	return (
		<Segmented
			value={mode}
			onChange={onChange}
			label={t("reader.title")}
			options={[
				{
					id: "pdf",
					label: t("reader.pdf"),
					icon: <BookOpen className="size-3.5 shrink-0" aria-hidden />,
				},
				{
					id: "notes",
					label: t("reader.notes"),
					icon: <FileText className="size-3.5 shrink-0" aria-hidden />,
				},
			]}
		/>
	);
}

export function MobileAgentToolbar({
	agents,
	loading,
	selectedAgentId,
	onSelectAgent,
	onOpenHistory,
}: {
	agents: AgentDescriptor[];
	loading: boolean;
	selectedAgentId: string | null;
	onSelectAgent: (agentId: string) => void;
	onOpenHistory: () => void;
}) {
	const { t } = useTranslation("mobile");
	const selectedAgent = agents.find((agent) => agent.id === selectedAgentId);
	return (
		<div className="flex min-w-0 items-center gap-0.5">
			<DropdownMenu>
				<DropdownMenuTrigger asChild disabled={loading || agents.length === 0}>
					<Button
						type="button"
						variant="ghost"
						size="sm"
						className="h-9 min-w-0 max-w-[30vw] justify-between gap-1 rounded-md px-2 font-normal text-xs md:max-w-[14rem]"
						aria-label={t("agent.switchBackend")}
						title={t("agent.switchBackend")}
					>
						<span className="truncate">
							{selectedAgent?.name ?? t("agent.defaultBackend")}
						</span>
						<ChevronDown className="size-3.5 shrink-0 text-muted-foreground" />
					</Button>
				</DropdownMenuTrigger>
				<DropdownMenuContent align="end" className="w-56">
					{agents.map((agent) => (
						<DropdownMenuItem
							key={agent.id}
							disabled={!agent.available}
							onSelect={() => {
								if (agent.id !== selectedAgentId) onSelectAgent(agent.id);
							}}
							className="gap-2"
						>
							<span className="min-w-0 flex-1 truncate">{agent.name}</span>
							{agent.id === selectedAgentId ? (
								<Check className="size-4 shrink-0" />
							) : null}
						</DropdownMenuItem>
					))}
				</DropdownMenuContent>
			</DropdownMenu>
			<Button
				type="button"
				variant="ghost"
				size="icon-sm"
				className="size-9"
				aria-label={t("agent.history")}
				onClick={onOpenHistory}
			>
				<History className="size-4" />
			</Button>
		</div>
	);
}
