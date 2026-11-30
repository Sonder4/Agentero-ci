import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
	type DriveAccount,
	type DrivePage,
	gdriveAccounts,
	gdriveList,
} from "@/lib/google-drive/api";
import {
	driveOperationSucceeded,
	reportDriveFailure,
} from "@/lib/google-drive/operation-result";
import { driveScopeLabelKey } from "@/lib/google-drive/scope";
import {
	driveAccountRootNodes,
	driveFilesToNodes,
	driveListTarget,
	isDriveVirtualPath,
} from "@/lib/google-drive/tree";
import type { FileNode } from "@/lib/vault";
import { loadDirChildren } from "@/lib/vault/store";

function connectionEpoch(connection: string) {
	let cancel = () => {};
	const cancelled = new Promise<null>((resolve) => {
		cancel = () => resolve(null);
	});
	return { connection, cancel, cancelled };
}

export function useDriveTree(enabled: boolean) {
	const { t } = useTranslation("settings");
	const [accounts, setAccounts] = useState<DriveAccount[]>([]);
	const inFlight = useRef(new Map<string, Promise<void>>());
	const refreshAccounts = useRef<() => void>(() => {});
	const generations = useRef(
		new Map<string, ReturnType<typeof connectionEpoch>>(),
	);
	const [children, setChildren] = useState<ReadonlyMap<string, FileNode[]>>(
		() => new Map(),
	);
	useEffect(() => {
		if (!enabled) return;
		let revision = 0;
		const reload = async () => {
			const current = ++revision;
			try {
				const next = await gdriveAccounts();
				if (current === revision) {
					const connected = new Map(
						next
							.filter((account) => account.status === "connected")
							.map((account) => {
								const connection = account.connectionGeneration ?? "";
								const previous = generations.current.get(account.id);
								return [
									account.id,
									previous && previous.connection === connection
										? previous
										: connectionEpoch(connection),
								] as const;
							}),
					);
					const invalidated = [...generations.current.keys()].filter(
						(id) => generations.current.get(id) !== connected.get(id),
					);
					for (const id of invalidated) generations.current.get(id)?.cancel();
					for (const path of inFlight.current.keys()) {
						if (invalidated.includes(path.split("/")[1]))
							inFlight.current.delete(path);
					}
					generations.current = connected;
					if (invalidated.length)
						setChildren(
							(previous) =>
								new Map(
									[...previous].filter(
										([path]) => !invalidated.includes(path.split("/")[1]),
									),
								),
						);
					driveOperationSucceeded("accounts");
					setAccounts((previous) => {
						const same =
							previous.length === next.length &&
							previous.every((account, index) => {
								const other = next[index];
								return (
									account.id === other.id &&
									account.connectionGeneration === other.connectionGeneration &&
									account.status === other.status &&
									account.nickname === other.nickname &&
									account.label === other.label
								);
							});
						return same ? previous : next;
					});
				}
			} catch (error) {
				if (current === revision) reportDriveFailure("accounts", error);
			}
		};
		const onFocus = () => void reload();
		refreshAccounts.current = onFocus;
		onFocus();
		window.addEventListener("focus", onFocus);
		return () => {
			revision++;
			refreshAccounts.current = () => {};
			for (const epoch of generations.current.values()) epoch.cancel();
			generations.current = new Map();
			inFlight.current.clear();
			setChildren(new Map());
			window.removeEventListener("focus", onFocus);
		};
	}, [enabled]);

	const driveRoots = useMemo(() => {
		if (!enabled) return [];
		const roots = driveAccountRootNodes(accounts);
		const project = (node: FileNode): FileNode => {
			const list = children.get(node.path);
			const target = driveListTarget(node.path);
			return {
				...node,
				name:
					target?.folderId === null
						? t(`googleDrive.${driveScopeLabelKey(target.scope)}`)
						: node.name,
				childrenPending: node.childrenPending && !list,
				children: (list ?? node.children)?.map(project),
			};
		};
		return roots.map(project);
	}, [accounts, children, enabled, t]);

	const loadChildren = useCallback((path: string) => {
		if (!isDriveVirtualPath(path)) return loadDirChildren(path);
		const target = driveListTarget(path);
		if (!target) return;
		const generation = generations.current.get(target.accountId);
		if (!generation) return;
		const isCurrent = () =>
			generations.current.get(target.accountId) === generation;
		const pending = inFlight.current.get(path);
		if (pending) return pending;
		const request = (async () => {
			try {
				const listed = new Map<string, FileNode>();
				let token: string | null = null;
				const seen = new Set<string>();
				do {
					const page: DrivePage | null = await Promise.race([
						gdriveList(
							target.accountId,
							target.folderId,
							null,
							token,
							target.scope,
						),
						generation.cancelled,
					]);
					if (!page || !isCurrent()) return;
					for (const node of driveFilesToNodes(path, page.files))
						listed.set(node.id, node);
					token = page.nextPageToken;
					if (token && seen.has(token))
						throw new Error("gdrive_repeated_page_token");
					if (token) seen.add(token);
				} while (token);
				driveOperationSucceeded("list");
				setChildren((previous) =>
					isCurrent()
						? new Map(previous).set(path, [...listed.values()])
						: previous,
				);
			} catch (error) {
				if (isCurrent()) {
					reportDriveFailure("list", error);
					refreshAccounts.current();
				}
			} finally {
				if (isCurrent()) inFlight.current.delete(path);
			}
		})();
		inFlight.current.set(path, request);
		return request;
	}, []);

	return { driveRoots, loadChildren };
}
