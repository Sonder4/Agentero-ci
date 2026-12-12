import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import type { AgentTurnTelemetry } from "@/lib/agent/api";

function seconds(ms: number | null | undefined): string | null {
	if (ms === null || ms === undefined) return null;
	const value = ms / 1000;
	return value >= 10 ? value.toFixed(0) : value.toFixed(1);
}

function tokenCount(value: number | null | undefined): string | null {
	if (value === null || value === undefined) return null;
	if (value < 1000) return String(value);
	if (value < 1_000_000) return `${(value / 1000).toFixed(1)}k`;
	return `${(value / 1_000_000).toFixed(2)}M`;
}

/** Compact one-line summary of a finished turn; empty when nothing was reported. */
export function telemetrySummary(
	telemetry: AgentTurnTelemetry,
	t: TFunction<"agent">,
): string {
	const parts: string[] = [];
	const elapsed = seconds(telemetry.elapsedMs);
	if (elapsed) parts.push(t("telemetry.elapsed", { seconds: elapsed }));
	const total =
		tokenCount(telemetry.totalTokens) ??
		tokenCount(
			(telemetry.inputTokens ?? 0) + (telemetry.outputTokens ?? 0) || undefined,
		);
	if (total) parts.push(t("telemetry.tokens", { count: total }));
	if (telemetry.tokensPerSecond) {
		parts.push(
			t("telemetry.tokensPerSecond", { rate: telemetry.tokensPerSecond }),
		);
	}
	if (telemetry.cost) {
		parts.push(
			t("telemetry.cost", {
				amount: telemetry.cost.amount,
				currency: telemetry.cost.currency,
			}),
		);
	}
	return parts.join(" · ");
}

/** Plain hover details: first-token latency, tool time, and model id. */
export function telemetryDetails(
	telemetry: AgentTurnTelemetry,
): string | undefined {
	const details: string[] = [];
	const ttft = seconds(telemetry.ttftMs);
	if (ttft) details.push(`ttft ${ttft}s`);
	const tool = seconds(telemetry.toolMs);
	if (tool) details.push(`tools ${tool}s`);
	if (telemetry.modelId) details.push(telemetry.modelId);
	return details.length > 0 ? details.join(" · ") : undefined;
}

export function AgentTurnTelemetryLine({
	telemetry,
}: {
	telemetry: AgentTurnTelemetry;
}) {
	const { t } = useTranslation("agent");
	const label = telemetrySummary(telemetry, t);
	if (!label) return null;
	const details = telemetryDetails(telemetry);
	return (
		<div
			className="px-1 text-muted-foreground text-xs leading-none"
			title={details}
		>
			{label}
		</div>
	);
}
