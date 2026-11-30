/** Typed desktop LaTeX operations shared by build, editor and PDF surfaces. */
import { invoke } from "@tauri-apps/api/core";
import {
	bridgeRelativePath,
	currentBridgeVault,
	invokeVaultRpc,
	isBridgeVaultPath,
} from "@/lib/bridge/vault-scope";
import type { ApiResult, JobLane, JobSnapshot } from "@/lib/core/bindings";
import { joinPath } from "@/lib/core/path";
import { invoke as invokeWorkspace } from "@/lib/core/workspace-transport";

export type LatexTool = {
	command: string;
	args: string[];
	env?: Record<string, string>;
	cwd?: string;
};
export type LatexRecipe = { name: string; tools: LatexTool[] };
export type LatexBuildOptions = {
	recipe?: LatexRecipe | null;
	outDir?: string;
	auxDir?: string;
	jobname?: string;
	force?: boolean;
	clean?: boolean;
};
export type LatexArtifacts = {
	pdfPath: string;
	logPath: string;
	synctexPath: string;
	flsPath: string;
	outDir: string;
	auxDir: string;
};
export type LatexProjectInfo = {
	rootPath: string;
	candidates: string[];
	texFiles: string[];
	bibFiles: string[];
	dependencies: string[];
};
export type LatexDiagnostic = {
	path: string;
	line: number;
	column: number;
	severity: "error" | "warning" | "info";
	message: string;
	source: string;
};
export type LatexCompileLog = { jobId: string; rootPath: string; line: string };
export type LatexCompileResult = {
	jobId: string;
	rootPath: string;
	success: boolean;
	pdfPath: string;
	logPath: string;
	synctexPath: string;
	dependencies: string[];
	diagnostics: LatexDiagnostic[];
};
export type LatexBuildFinishedEvent = LatexCompileResult;
export type SyncTexLocation = {
	page: number;
	x: number;
	y: number;
	width: number;
	height: number;
};
export type SyncTexSource = { path: string; line: number; column: number };

async function call<T>(
	command: string,
	args: Record<string, unknown>,
): Promise<T> {
	const result = await invokeWorkspace<ApiResult<T>>(command, args);
	if (!result.ok) throw new Error(result.error?.message ?? command);
	return result.data as T;
}

export function enqueueLatexBuild(args: {
	vaultPath: string;
	texPath: string;
	engine: string;
	build?: LatexBuildOptions | null;
	lane?: JobLane | null;
	force?: boolean;
}): Promise<ApiResult<JobSnapshot>> {
	return invoke("job_latex_compile_enqueue", { args });
}
export const getLatexArtifacts = (
	rootPath: string,
	build?: LatexBuildOptions | null,
): Promise<LatexArtifacts> => {
	if (!isBridgeVaultPath(rootPath))
		return call("latex_build_artifacts", { rootPath, build: build ?? null });
	const vault = currentBridgeVault(rootPath);
	return invokeVaultRpc<Record<keyof LatexArtifacts, string | null>>(
		rootPath,
		"writing_build_artifacts",
		{
			rootPath: bridgeRelativePath(rootPath, vault),
		},
	).then(({ pdfPath, logPath, synctexPath, flsPath, outDir, auxDir }) => {
		const resolve = (path: string | null) =>
			path === null
				? ""
				: joinPath(vault.handle, bridgeRelativePath(path, vault));
		return {
			pdfPath: resolve(pdfPath),
			logPath: resolve(logPath),
			synctexPath: resolve(synctexPath),
			flsPath: resolve(flsPath),
			outDir: resolve(outDir),
			auxDir: resolve(auxDir),
		};
	});
};
export const inspectLatexProject = (
	texPath: string,
	vaultPath: string,
	rootPath?: string | null,
	build?: LatexBuildOptions | null,
): Promise<LatexProjectInfo> => {
	if (isBridgeVaultPath(vaultPath)) {
		const vault = currentBridgeVault(vaultPath);
		return invokeVaultRpc<
			Omit<LatexProjectInfo, "rootPath"> & { rootPath: string | null }
		>(vaultPath, "writing_project_inspect", {
			texPath: bridgeRelativePath(texPath, vault),
			rootPath: rootPath ? bridgeRelativePath(rootPath, vault) : null,
		}).then((info) => {
			const resolve = (path: string) =>
				joinPath(vaultPath, bridgeRelativePath(path, vault));
			return {
				rootPath: info.rootPath ? resolve(info.rootPath) : texPath,
				candidates: info.candidates.map(resolve),
				texFiles: info.texFiles.map(resolve),
				bibFiles: info.bibFiles.map(resolve),
				dependencies: info.dependencies.map(resolve),
			};
		});
	}
	return call("latex_project_inspect", {
		texPath,
		vaultPath,
		rootPath: rootPath ?? null,
		build: build ?? null,
	});
};
export const syncTexForward = (
	pdfPath: string,
	texPath: string,
	line: number,
	column = 1,
): Promise<SyncTexLocation[]> =>
	call("latex_synctex_forward", { pdfPath, texPath, line, column });
export const syncTexBackward = (
	pdfPath: string,
	page: number,
	x: number,
	y: number,
): Promise<SyncTexSource | null> =>
	call("latex_synctex_backward", { pdfPath, page, x, y });
export const cleanLatexArtifacts = (
	rootPath: string,
	build?: LatexBuildOptions | null,
): Promise<void> => call("latex_clean", { rootPath, build: build ?? null });
