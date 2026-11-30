import {
	type InvokeArgs,
	type InvokeOptions,
	invoke as invokeLocal,
} from "@tauri-apps/api/core";
import * as localEvents from "@tauri-apps/api/event";
import i18n from "@/i18n";
import {
	activeBridgeVaultPath,
	bridgeRelativePath,
	currentBridgeVault,
	invokeVaultRpc,
	isBridgeVaultPath,
} from "@/lib/bridge/vault-scope";
import { joinPath } from "@/lib/core/path";
import { isTabletWorkspace } from "@/lib/core/tauri";

type Params = Record<string, unknown>;

const sharedMethods = new Set([
	"vault_tree_build",
	"vault_tree_children",
	"vault_search",
	"paper_get",
	"paper_list",
	"paper_open_bundle",
	"paper_set_is_read",
	"paper_set_tags",
	"paper_page_counts",
	"paper_reading_activity_batch",
	"catalog_list_properties",
	"path_list_trash",
	"path_trash",
	"path_restore_item",
	"latex_synctex_forward",
	"latex_synctex_backward",
	"agent_list_agents",
	"agent_scan_catalog",
	"agent_probe_catalog",
	"agent_run_once",
	"agent_cancel_run",
	"agent_respond_permission",
	"agent_respond_elicitation",
	"agent_respond_ask_user",
	"agent_list_sessions",
	"agent_load_session",
	"agent_delete_session",
	"agent_warm",
	"agent_list_skills",
	"agent_resolve_citation",
]);

const remoteEvents = new Set([
	"agent:stream",
	"agent:completed",
	"agent:failed",
	"agent:tool",
	"agent:plan",
	"agent:usage",
	"agent:status",
	"agent:permission-request",
	"agent:models",
	"agent:effort",
	"agent:session-info",
	"agent:ask-user-request",
	"agent:elicitation-request",
	"agent:collaboration",
	"agent:fast-mode",
	"agent:commands",
	"agent:registry-changed",
	"compile:log",
	"compile:finished",
	"vault:file-changed",
	"paper:imported",
	"paper:assets-ready",
	"paper:renamed",
	"paper:marks-changed",
]);

const emptyAgents = {
	agents: [],
	defaultId: null,
	enabled: false,
	enabledAgents: [],
};
const emptyCatalog = {
	entries: [],
	customAgents: [],
	defaultId: null,
	enabled: false,
	proxyEnabled: false,
	proxyUrl: "",
	userAgent: "",
	userAgentProviderIds: "",
	enabledAgents: [],
};

function object(value: unknown): Params | undefined {
	return value !== null && typeof value === "object" && !Array.isArray(value)
		? (value as Params)
		: undefined;
}

function payload(args: InvokeArgs | undefined): Params {
	const params = object(args) ?? {};
	return object(params.args) ?? object(params.request) ?? params;
}

function remoteScope(command: string, params: Params): string | null {
	if (isBridgeVaultPath(params.vaultPath)) return params.vaultPath;
	if (typeof params.vaultPath === "string") return null;
	for (const value of Object.values(params)) {
		if (isBridgeVaultPath(value)) return value.split("/", 1)[0];
	}
	return sharedMethods.has(command) || command.startsWith("agent_")
		? activeBridgeVaultPath()
		: null;
}

function mapParams(command: string, params: Params, path: string): Params {
	const vault = currentBridgeVault(path);
	const { vaultPath: _vaultPath, ...remote } = params;
	if (command === "paper_list") return { projection: "desktop" };
	if (command === "vault_search")
		return { query: remote.query, limit: remote.limit };
	if (command === "vault_tree_children") {
		return { dirPath: bridgeRelativePath(String(remote.dirPath ?? ""), vault) };
	}
	for (const name of ["path", "target", "workingDir", "pdfPath", "texPath"]) {
		const value = remote[name];
		if (typeof value === "string")
			remote[name] = bridgeRelativePath(value, vault);
	}
	const context = object(remote.context);
	if (command === "agent_run_once" && Array.isArray(context?.anchors)) {
		remote.context = {
			...context,
			anchors: context.anchors.map((value) => {
				const anchor = object(value);
				if (!anchor) return value;
				const { paperPath, filePath } = anchor;
				return {
					...anchor,
					paperPath:
						typeof paperPath === "string"
							? bridgeRelativePath(paperPath, vault)
							: paperPath,
					filePath:
						typeof filePath === "string"
							? bridgeRelativePath(filePath, vault)
							: filePath,
				};
			}),
		};
	}
	return remote;
}

function eventPayload<T>(name: string, payload: T, path: string): T {
	const vault = currentBridgeVault(path);
	const resolve = (relative: string) =>
		joinPath(path, bridgeRelativePath(relative, vault));
	if (name === "paper:marks-changed") {
		const mark = payload as { paperPath: string };
		return { ...mark, paperPath: resolve(mark.paperPath) } as T;
	}
	if (
		name === "paper:imported" ||
		name === "paper:assets-ready" ||
		name === "paper:renamed"
	) {
		const paper = payload as { vaultId: string };
		if (paper.vaultId !== vault.vaultId)
			throw new Error("Unexpected Vault event");
		return { ...paper, vaultId: vault.handle } as T;
	}
	if (name === "compile:log" || name === "compile:finished") {
		const message = payload as {
			rootPath: string | null;
			pdfPath?: string | null;
			logPath?: string | null;
			synctexPath?: string | null;
			dependencies?: string[];
			diagnostics?: { path: string | null }[];
		};
		if (message.rootPath === null)
			throw new Error("Expected the compile root path");
		const rootPath = resolve(message.rootPath);
		if (name === "compile:log") return { ...message, rootPath } as T;
		return {
			...message,
			rootPath,
			pdfPath: message.pdfPath ? resolve(message.pdfPath) : "",
			logPath: message.logPath ? resolve(message.logPath) : "",
			synctexPath: message.synctexPath ? resolve(message.synctexPath) : "",
			dependencies: message.dependencies?.map(resolve) ?? [],
			diagnostics:
				message.diagnostics?.map((item) => ({
					...item,
					path: item.path ? resolve(item.path) : rootPath,
				})) ?? [],
		} as T;
	}
	if (name !== "vault:file-changed") return payload;
	const change = payload as {
		paths: string[];
		rename?: { from: string; to: string };
	};
	return {
		...change,
		paths: change.paths.map(resolve),
		rename: change.rename
			? { from: resolve(change.rename.from), to: resolve(change.rename.to) }
			: change.rename,
	} as T;
}

export async function invoke<T>(
	command: string,
	args?: InvokeArgs,
	options?: InvokeOptions,
): Promise<T> {
	if (!isTabletWorkspace()) return invokeLocal<T>(command, args, options);
	const params = payload(args);
	const path = remoteScope(command, params);
	if (!path) {
		if (!command.startsWith("agent_"))
			return invokeLocal<T>(command, args, options);
		if (command === "agent_list_agents" || command === "agent_scan_catalog") {
			return {
				ok: true,
				data: command === "agent_list_agents" ? emptyAgents : emptyCatalog,
				error: null,
			} as T;
		}
		return {
			ok: false,
			data: null,
			error: {
				code: "bridge_unavailable",
				message: "Open a paired desktop Vault to use an Agent",
			},
		} as T;
	}
	try {
		if (!sharedMethods.has(command)) {
			return {
				ok: false,
				data: null,
				error: {
					code: "bridge_unsupported",
					message: i18n.t("mobile:bridgeErrors.unsupported"),
				},
			} as T;
		}
		let data = await invokeVaultRpc(
			path,
			command,
			mapParams(command, params, path),
		);
		if (command === "latex_synctex_backward" && data) {
			const source = data as { path: string };
			data = {
				...source,
				path: joinPath(
					path,
					bridgeRelativePath(source.path, currentBridgeVault(path)),
				),
			};
		}
		return { ok: true, data, error: null } as T;
	} catch (error) {
		const failure = error as Error & { code?: string; details?: unknown };
		return {
			ok: false,
			data: null,
			error: {
				code: failure.code ?? "bridge_request_failed",
				message: failure.message ?? String(error),
				details: failure.details,
			},
		} as T;
	}
}

type EventTarget = Pick<typeof localEvents, "listen" | "once">;

export async function listen<T>(
	name: localEvents.EventName,
	callback: localEvents.EventCallback<T>,
	target: EventTarget = localEvents,
): Promise<localEvents.UnlistenFn> {
	if (!isTabletWorkspace() || !remoteEvents.has(name))
		return target.listen(name, callback);
	const offLocal = await target.listen<T>(name, (event) => {
		if (!activeBridgeVaultPath()) callback(event);
	});
	try {
		const offRemote = await localEvents.listen<T>(
			`bridge:event:${name}`,
			(event) => {
				const path = activeBridgeVaultPath();
				if (!path) return;
				let value: T;
				try {
					value = eventPayload(name, event.payload, path);
				} catch {
					return;
				}
				callback({ ...event, event: name, payload: value });
			},
		);
		return () => {
			offLocal();
			offRemote();
		};
	} catch (error) {
		offLocal();
		throw error;
	}
}

export async function once<T>(
	name: localEvents.EventName,
	callback: localEvents.EventCallback<T>,
	target: EventTarget = localEvents,
): Promise<localEvents.UnlistenFn> {
	if (!isTabletWorkspace() || !remoteEvents.has(name))
		return target.once(name, callback);
	let complete = false;
	let off: localEvents.UnlistenFn | undefined;
	off = await listen<T>(
		name,
		(event) => {
			if (complete) return;
			complete = true;
			off?.();
			callback(event);
		},
		target,
	);
	if (complete) off();
	return off;
}

export function emit<T>(event: string, payload?: T): Promise<void> {
	return localEvents.emit(event, payload);
}
export type Event<T> = localEvents.Event<T>;
export type EventCallback<T> = localEvents.EventCallback<T>;
