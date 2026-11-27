import { type BridgeClientStatus, bridgeRpc } from "@/lib/bridge/client";
import { withBridgeErrorMessage } from "@/lib/bridge/errors";

const PREFIX = "remote:bridge-";

export const OPEN_BRIDGE_VAULT_EVENT = "agentero:open-bridge-vault";

export function requestBridgeVault(): void {
	window.dispatchEvent(new Event(OPEN_BRIDGE_VAULT_EVENT));
}

type BridgeVaultInfo = {
	vaultId: string;
	vaultName: string;
	capabilities: string[];
};

export type BridgeVault = BridgeVaultInfo & {
	serverId: string;
	handle: string;
};

let pairedVault: BridgeVault | null = null;
let knownVault: BridgeVault | null = null;
let activeVaultPath: string | null = null;
let connectionRevision = 0;
let identification: {
	serverId: string;
	result: Promise<BridgeVault | null>;
} | null = null;

export function isBridgeVaultPath(
	path: unknown,
): path is `remote:bridge-${string}` {
	return typeof path === "string" && path.startsWith(PREFIX);
}

export function setBridgeVaultPath(path: string | null): void {
	activeVaultPath = isBridgeVaultPath(path) ? path : null;
}

export function activeBridgeVaultPath(): string | null {
	return activeVaultPath;
}

export function bridgeVaultName(path: string): string | undefined {
	return knownVault?.handle === path ? knownVault.vaultName : undefined;
}

export function currentBridgeVault(path: string): BridgeVault {
	if (
		!pairedVault ||
		!(path === pairedVault.handle || path.startsWith(`${pairedVault.handle}/`))
	) {
		throw new Error("The paired Vault is unavailable");
	}
	return pairedVault;
}

export function bridgeRelativePath(path: string, vault: BridgeVault): string {
	if (path === vault.handle) return "";
	const relative = path.startsWith(`${vault.handle}/`)
		? path.slice(vault.handle.length + 1)
		: path;
	if (
		/^(?:[/\\]|[a-z]+:)|\\/i.test(relative) ||
		relative.includes("\0") ||
		relative.split("/").includes("..")
	) {
		throw new Error("Expected a path inside the paired Vault");
	}
	return relative;
}

export async function identifyBridgeVault(
	status: Pick<BridgeClientStatus, "connected" | "serverId">,
): Promise<BridgeVault | null> {
	if (!status.connected || !status.serverId) {
		connectionRevision++;
		pairedVault = null;
		identification = null;
		return null;
	}
	const { serverId } = status;
	if (identification?.serverId === serverId) return identification.result;
	const revision = ++connectionRevision;
	if (pairedVault?.serverId !== serverId) pairedVault = null;
	const result = withBridgeErrorMessage(
		bridgeRpc<BridgeVaultInfo>("vault_info"),
	)
		.then((info) => {
			if (revision !== connectionRevision) return null;
			if (
				typeof info?.vaultId !== "string" ||
				!info.vaultId ||
				typeof info.vaultName !== "string" ||
				!Array.isArray(info.capabilities)
			) {
				throw new Error(
					"The paired computer did not identify its shared Vault",
				);
			}
			pairedVault = {
				...info,
				serverId,
				handle:
					PREFIX + encodeURIComponent(JSON.stringify([serverId, info.vaultId])),
			};
			knownVault = pairedVault;
			return pairedVault;
		})
		.finally(() => {
			if (identification?.result === result) identification = null;
		});
	identification = { serverId, result };
	return result;
}

export async function invokeVaultRpc<T>(
	vaultPath: string,
	method: string,
	params?: Record<string, unknown>,
): Promise<T> {
	const vault = currentBridgeVault(vaultPath);
	const revision = connectionRevision;
	const response = await withBridgeErrorMessage(bridgeRpc<T>(method, params));
	if (revision !== connectionRevision || pairedVault?.handle !== vault.handle) {
		throw new Error("The paired Vault changed during the request");
	}
	return response;
}
