import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import {
	commands,
	type ImageRoute,
	type OnlineMode,
	type OnlineProvider,
} from "@/lib/core/bindings";
import { callResult } from "@/lib/core/ipc";

export const onlineProviders = ["image", "search"] as const;

export const onlineStatus = (vault: string, provider: OnlineProvider) =>
	callResult(() => commands.pluginOnlineStatus(vault, provider));

export const configureOnline = (
	vault: string,
	provider: OnlineProvider,
	enabled: boolean,
	key: string | null,
	route: ImageRoute | null,
) =>
	callResult(() =>
		commands.pluginOnlineConfigure(vault, provider, enabled, key, route),
	);

export const runOnline = (
	vault: string,
	mode: OnlineMode,
	jobId: string,
	input: string,
) => callResult(() => commands.pluginOnlineRun(vault, mode, jobId, input));

export const cancelOnline = (provider: OnlineProvider, jobId: string) =>
	callResult(() => commands.pluginOnlineCancel(provider, jobId));

export const saveOnline = (vault: string, jobId: string) =>
	callResult(() => commands.pluginOnlineSave(vault, jobId));

export function useOnlineStatus(vault: string | null) {
	const [snapshot, setSnapshot] = useState<{
		vault: string;
		providers: Record<OnlineProvider, Awaited<ReturnType<typeof onlineStatus>>>;
	} | null>(null);
	useEffect(() => {
		if (!vault) return;
		let cancelled = false;
		let generation = 0;
		const refresh = async () => {
			const request = ++generation;
			try {
				const [image, search] = await Promise.all(
					onlineProviders.map((provider) => onlineStatus(vault, provider)),
				);
				if (!cancelled && generation === request)
					setSnapshot({ vault, providers: { image, search } });
			} catch {
				if (!cancelled && generation === request) setSnapshot(null);
			}
		};
		void refresh();
		const subscription = listen("plugins:changed", () => void refresh());
		void subscription.catch(() => undefined);
		return () => {
			cancelled = true;
			void subscription.then(
				(unlisten) => unlisten(),
				() => undefined,
			);
		};
	}, [vault]);
	return snapshot?.vault === vault ? snapshot.providers : null;
}
