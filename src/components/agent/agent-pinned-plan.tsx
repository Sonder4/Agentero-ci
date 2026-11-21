import { ChevronDown, Circle, CircleCheck, CircleDot } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
	Collapsible,
	CollapsibleContent,
	CollapsibleTrigger,
} from "@/components/ui/collapsible";
import { useAgentSessionStore } from "@/lib/agent/agent-session-store";

export function AgentPinnedPlan() {
	const { t } = useTranslation("agent");
	const plan = useAgentSessionStore((state) => {
		const session = state.sessions.find(
			(entry) => entry.id === state.activeTabId,
		);
		if (!session) return undefined;
		for (let index = session.lines.length - 1; index >= 0; index -= 1) {
			const line = session.lines[index];
			if (line.kind === "agent") {
				const part = line.parts
					.slice()
					.reverse()
					.find((entry) => entry.type === "plan");
				return part?.entries;
			}
		}
		return undefined;
	});
	if (!plan?.length) return null;
	const completed = plan.filter((entry) => entry.status === "completed").length;
	return (
		<Collapsible className="mx-auto w-full max-w-[35rem] shrink-0 px-3">
			<CollapsibleTrigger
				data-ui-action="agent.plan.toggle"
				className="group flex min-h-7 w-full items-center gap-1.5 rounded px-1 text-left text-muted-foreground text-xs hover:text-foreground focus-visible:outline-ring"
			>
				<span className="truncate">
					{t("plan.title")} ·{" "}
					{t("plan.steps", { completed, total: plan.length })}
				</span>
				<ChevronDown
					className="size-3 shrink-0 -rotate-90 transition-transform group-data-[state=open]:rotate-0"
					aria-hidden
				/>
			</CollapsibleTrigger>
			<CollapsibleContent>
				<ol className="mb-2 max-h-32 space-y-1 overflow-auto px-1 text-muted-foreground text-xs">
					{plan.map((entry) => {
						const Icon =
							entry.status === "completed"
								? CircleCheck
								: entry.status === "in_progress"
									? CircleDot
									: Circle;
						return (
							<li
								key={`${entry.priority}:${entry.content}`}
								className="flex items-start gap-2"
							>
								<Icon className="mt-0.5 size-3 shrink-0" aria-hidden />
								{entry.content}
							</li>
						);
					})}
				</ol>
			</CollapsibleContent>
		</Collapsible>
	);
}
