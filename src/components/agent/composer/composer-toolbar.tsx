import {
	Context,
	ContextContent,
	ContextContentHeader,
	ContextTrigger,
} from "@/components/agent/elements/context";

export function ComposerToolbar({
	activeUsage,
}: {
	activeUsage: { used: number; size: number } | null;
}) {
	return activeUsage && activeUsage.size > 0 ? (
		<Context usedTokens={activeUsage.used} maxTokens={activeUsage.size}>
			<ContextTrigger className="h-7 gap-1 px-1.5 text-xs" />
			<ContextContent>
				<ContextContentHeader />
			</ContextContent>
		</Context>
	) : null;
}
