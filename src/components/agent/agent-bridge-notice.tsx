import { WifiOff } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
	type AgentBridgeGate,
	isAgentBridgeBlocked,
} from "@/components/agent/hooks/use-agent-bridge-gate";
import { Button } from "@/components/ui/button";
import { requestBridgeVault } from "@/lib/bridge/vault-scope";
import { cn } from "@/lib/core/utils";

/**
 * Where the notice goes. With no messages it sits centered in the empty
 * conversation area; once there are messages (or a history row is still
 * restoring) it docks above the composer so the transcript stays readable.
 */
export function agentBridgeNoticePlacement({
	transcriptEmpty,
	restoring,
}: {
	transcriptEmpty: boolean;
	restoring: boolean;
}): "transcript" | "composer" {
	return transcriptEmpty && !restoring ? "transcript" : "composer";
}

/** Tablet only: why the Agent is off, and the way back to the computer. */
export function AgentBridgeNotice({
	gate,
	className,
}: {
	gate: AgentBridgeGate;
	className?: string;
}) {
	const { t } = useTranslation("agent");
	if (!isAgentBridgeBlocked(gate)) return null;
	const noVault = gate === "noVault";
	return (
		<div
			role="status"
			data-agent-bridge-notice={gate}
			className={cn(
				"mx-3 mt-2 mb-3 shrink-0 rounded-lg border border-border bg-muted/40 px-3 py-2.5",
				className,
			)}
		>
			<div className="flex items-start gap-2.5">
				<WifiOff
					className="mt-0.5 size-4 shrink-0 text-muted-foreground"
					aria-hidden
				/>
				<div className="min-w-0 flex-1">
					<p className="break-words font-medium text-sm leading-snug">
						{noVault ? t("bridge.noVaultTitle") : t("bridge.disconnectedTitle")}
					</p>
					<p className="mt-1 break-words text-muted-foreground text-xs leading-relaxed">
						{noVault
							? t("bridge.noVaultDescription")
							: t("bridge.disconnectedDescription")}
					</p>
					<Button
						type="button"
						size="sm"
						className="mt-2"
						data-ui-action="agent.bridge.connect"
						onClick={() => requestBridgeVault()}
					>
						{noVault ? t("bridge.openVault") : t("bridge.connect")}
					</Button>
				</div>
			</div>
		</div>
	);
}
