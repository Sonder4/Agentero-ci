/**
 * Virtual workspace paths for the Research Lab surfaces.
 *
 * They follow the Library / Trash / Zen convention: a stable virtual path is
 * also the panel id, so a restored layout finds the same panel and no
 * filesystem probe ever runs for these tabs.
 */

import i18n from "@/i18n";

export const EXPERIMENTS_VIRTUAL_PATH = "agentero:experiments";

const TERMINAL_PREFIX = "agentero:terminal";

export function isExperimentsVirtualPath(path: string): boolean {
	return path === EXPERIMENTS_VIRTUAL_PATH;
}

/**
 * `agentero:terminal?machine=<id>` for an SSH shell, `agentero:terminal` for
 * the local login shell. `cwd` is optional and local-only.
 */
export function terminalVirtualPath(options?: {
	machine?: string | null;
	cwd?: string | null;
}): string {
	const params = new URLSearchParams();
	if (options?.machine) params.set("machine", options.machine);
	if (options?.cwd && !options.machine) params.set("cwd", options.cwd);
	const query = params.toString();
	return query ? `${TERMINAL_PREFIX}?${query}` : TERMINAL_PREFIX;
}

export function isTerminalVirtualPath(path: string): boolean {
	return path === TERMINAL_PREFIX || path.startsWith(`${TERMINAL_PREFIX}?`);
}

export function terminalTarget(path: string): {
	machine: string | null;
	cwd: string | null;
} {
	if (!isTerminalVirtualPath(path)) return { machine: null, cwd: null };
	const query = path.includes("?") ? path.slice(path.indexOf("?") + 1) : "";
	const params = new URLSearchParams(query);
	return {
		machine: params.get("machine"),
		cwd: params.get("cwd"),
	};
}

export function experimentsTitle(): string {
	return i18n.t("sidebar:experiments.title", { defaultValue: "实验" });
}

export function terminalTitle(path: string): string {
	const { machine } = terminalTarget(path);
	return machine
		? i18n.t("sidebar:terminal.sshTitle", {
				machine,
				defaultValue: "终端 · {{machine}}",
			})
		: i18n.t("sidebar:terminal.title", { defaultValue: "终端" });
}
