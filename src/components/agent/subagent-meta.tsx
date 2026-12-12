import { useTranslation } from "react-i18next";
import type { AgentSubagentMeta } from "@/lib/agent/api";

/** Compact label for a tool call that spawns or tracks a subagent. */
export function SubagentMetaLine({
	subagent,
}: {
	subagent: AgentSubagentMeta;
}) {
	const { t } = useTranslation("agent");
	const type = subagent.agentType?.trim();
	const background = subagent.background ? t("subagent.background") : undefined;
	const description = subagent.description?.trim() || undefined;
	const label = type
		? t("subagent.badge", { type })
		: t("subagent.badgeGeneric");
	const detail = [background, description].filter(Boolean).join(" · ");
	return (
		<div className="flex min-w-0 flex-col gap-0.5 px-2 pb-1 text-muted-foreground text-xs leading-none">
			<span className="truncate">{label}</span>
			{detail ? <span className="truncate opacity-80">{detail}</span> : null}
		</div>
	);
}
