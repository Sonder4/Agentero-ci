import { ChevronDown } from "lucide-react";
import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import {
	Collapsible,
	CollapsibleContent,
	CollapsibleTrigger,
} from "@/components/ui/collapsible";
import type { AgentPart } from "@/lib/agent/chat-state";
import { summarizeTurnChanges } from "@/lib/agent/turn-changes";
import { toVaultRelative } from "@/lib/core/path";
import { vaultStore } from "@/lib/vault/store";

export function AgentTurnChanges({
	parts,
	open,
	onOpenChange,
}: {
	parts: AgentPart[];
	open: boolean;
	onOpenChange: (open: boolean) => void;
}) {
	const { t } = useTranslation("agent");
	const vaultPath = useStore(vaultStore, (state) => state.vaultPath);
	const files = useMemo(() => summarizeTurnChanges(parts), [parts]);
	if (!files.length) return null;
	const added = files.reduce((sum, file) => sum + file.added, 0);
	const removed = files.reduce((sum, file) => sum + file.removed, 0);
	const partial = files.some((file) => file.partial);
	const hasTex = files.some((file) => file.path.toLowerCase().endsWith(".tex"));
	return (
		<Collapsible open={open} onOpenChange={onOpenChange} className="min-w-0">
			<CollapsibleTrigger
				data-ui-action="agent.turnChanges.toggle"
				className="group flex min-h-6 w-full items-center gap-1.5 rounded text-left text-muted-foreground text-xs hover:text-foreground focus-visible:outline-ring"
			>
				<span className="truncate">
					{t("changes.files", { count: files.length })}
				</span>
				<span className="shrink-0 tabular-nums">
					+{added} −{removed}
				</span>
				{partial ? (
					<span className="shrink-0">{t("changes.preview")}</span>
				) : null}
				<ChevronDown
					className="size-3 shrink-0 -rotate-90 transition-transform group-data-[state=open]:rotate-0"
					aria-hidden
				/>
			</CollapsibleTrigger>
			{hasTex ? (
				<button
					type="button"
					hidden
					disabled
					data-ui-action="agent.turnChanges.review"
				>
					{t("changes.review")}
				</button>
			) : null}
			<CollapsibleContent className="mt-1 space-y-1.5 pl-2 text-xs">
				{files.map((file) => {
					const label = toVaultRelative(vaultPath, file.path);
					return (
						<details key={file.path} className="min-w-0">
							<summary
								data-ui-action={`agent.turnChanges.file.${label}`}
								title={file.path}
								className="cursor-pointer truncate py-1 text-muted-foreground hover:text-foreground"
							>
								{label}
							</summary>
							{file.diff ? (
								<pre className="max-h-52 overflow-auto whitespace-pre-wrap break-all py-1 text-[0.75rem]">
									{file.diff.map((chunk) => (
										<span
											key={chunk.key}
											className={
												chunk.added
													? "text-[var(--success)]"
													: chunk.removed
														? "text-destructive"
														: "text-muted-foreground"
											}
										>
											{chunk.added || chunk.removed
												? chunk.value.replace(
														/^(.+)/gm,
														chunk.added ? "+ $1" : "− $1",
													)
												: chunk.value}
										</span>
									))}
								</pre>
							) : (
								<p className="py-1 text-muted-foreground">
									{t("changes.previewUnavailable")}
								</p>
							)}
						</details>
					);
				})}
			</CollapsibleContent>
		</Collapsible>
	);
}
