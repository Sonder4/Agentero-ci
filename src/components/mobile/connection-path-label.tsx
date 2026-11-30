import { useTranslation } from "react-i18next";
import type { BridgeConnectionPath } from "@/lib/bridge/path";
import { cn } from "@/lib/core/utils";

const TRANSPORT_KEYS = {
	"ipv6-direct": "connectionPath.ipv6",
	"ipv4-lan-direct": "connectionPath.ipv4Lan",
	"ipv4-public-direct": "connectionPath.ipv4",
	"iroh-relay": "connectionPath.irohRelay",
	relay: "connectionPath.wss",
} as const;

/** "Direct · IPv6 · 84 ms" or "Relay · iroh · 324 ms" for one Bridge connection. */
export function ConnectionPathLabel({
	connection,
	className,
}: {
	connection: BridgeConnectionPath;
	className?: string;
}) {
	const { t } = useTranslation("common");
	const transport =
		TRANSPORT_KEYS[connection.path as keyof typeof TRANSPORT_KEYS];
	const parts = [
		t(connection.direct ? "connectionPath.direct" : "connectionPath.relay"),
		transport ? t(transport) : connection.path,
		connection.rttMs === undefined
			? undefined
			: t("connectionPath.rtt", { ms: Math.round(connection.rttMs) }),
	].filter(Boolean);
	return (
		<span
			data-bridge-path={connection.path}
			className={cn("inline-flex items-center gap-1.5", className)}
		>
			<span
				aria-hidden
				className={cn(
					"size-1.5 shrink-0 rounded-full",
					connection.direct ? "bg-emerald-500" : "bg-amber-500",
				)}
			/>
			{parts.join(" · ")}
		</span>
	);
}
