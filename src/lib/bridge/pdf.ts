import { bridgeRpc } from "@/lib/bridge/client";
import {
	type BridgeFileVersion,
	getCachedBridgeFile,
	putCachedBridgeFile,
} from "@/lib/bridge/file-cache";
import {
	bridgeRelativePath,
	currentBridgeVault,
	invokeVaultRpc,
} from "@/lib/bridge/vault-scope";

export const BRIDGE_READ_CHUNK_BYTES = 256 * 1024;

const pendingPdfLoads = new Map<string, Promise<Blob>>();

type BridgeReadBytesResult = {
	file: BridgeFileVersion;
	offset: number;
	bytesB64: string;
};

function decodeBase64Url(value: string): Uint8Array {
	const normalized = value.replace(/-/g, "+").replace(/_/g, "/");
	const padded = normalized.padEnd(Math.ceil(normalized.length / 4) * 4, "=");
	const binary = atob(padded);
	return Uint8Array.from(binary, (character) => character.charCodeAt(0));
}

async function fetchBridgePaperPdf(paperPath: string): Promise<Blob> {
	const file = await bridgeRpc<BridgeFileVersion>("bridge_paper_pdf_info", {
		paperPath,
	});
	return fetchBridgeFile(file, bridgeRpc);
}

type Rpc = <T>(method: string, params: Record<string, unknown>) => Promise<T>;

async function fetchBridgeFile(
	file: BridgeFileVersion,
	rpc: Rpc,
	scope?: string,
): Promise<Blob> {
	const cached = scope
		? await getCachedBridgeFile(file, scope)
		: await getCachedBridgeFile(file);
	if (cached) return cached;

	const chunks: Uint8Array[] = [];
	let offset = 0;
	while (offset < file.size) {
		const result = await rpc<BridgeReadBytesResult>("bridge_read_bytes", {
			path: file.path,
			offset,
			len: BRIDGE_READ_CHUNK_BYTES,
		});
		if (
			result.offset !== offset ||
			result.file.path !== file.path ||
			result.file.size !== file.size ||
			result.file.modifiedAt !== file.modifiedAt ||
			result.file.sha256 !== file.sha256
		) {
			throw new Error("The desktop PDF changed while it was being downloaded");
		}
		const chunk = decodeBase64Url(result.bytesB64);
		if (
			chunk.byteLength === 0 ||
			chunk.byteLength > Math.min(BRIDGE_READ_CHUNK_BYTES, file.size - offset)
		) {
			throw new Error("The desktop PDF ended before the advertised size");
		}
		chunks.push(chunk);
		offset += chunk.byteLength;
	}
	const blob = new Blob(chunks, { type: "application/pdf" });
	if (scope) {
		const digest = await crypto.subtle.digest(
			"SHA-256",
			await blob.arrayBuffer(),
		);
		const sha256 = Array.from(new Uint8Array(digest), (byte) =>
			byte.toString(16).padStart(2, "0"),
		).join("");
		if (sha256 !== file.sha256)
			throw new Error("The downloaded file did not match its SHA-256");
		await putCachedBridgeFile(file, blob, scope);
	} else {
		await putCachedBridgeFile(file, blob);
	}
	return blob;
}

export async function loadBridgeVaultFile(path: string): Promise<Blob> {
	const vault = currentBridgeVault(path);
	const relative = bridgeRelativePath(path, vault);
	const rpc: Rpc = (method, params) =>
		invokeVaultRpc(vault.handle, method, params);
	const file = await rpc<BridgeFileVersion>("bridge_file_info", {
		path: relative,
	});
	if (file.path !== relative)
		throw new Error("The desktop returned a different Vault file");
	const key = JSON.stringify([
		vault.handle,
		file.path,
		file.modifiedAt,
		file.size,
		file.sha256,
	]);
	const existing = pendingPdfLoads.get(key);
	if (existing) return existing;
	const pending = fetchBridgeFile(file, rpc, vault.handle).finally(() =>
		pendingPdfLoads.delete(key),
	);
	pendingPdfLoads.set(key, pending);
	return pending;
}

/** Fetch a paper PDF over the paired Bridge, preferring the app-sandbox cache. */
export function loadBridgePaperPdf(paperPath: string): Promise<Blob> {
	const existing = pendingPdfLoads.get(paperPath);
	if (existing) return existing;
	const pending = fetchBridgePaperPdf(paperPath).finally(() => {
		pendingPdfLoads.delete(paperPath);
	});
	pendingPdfLoads.set(paperPath, pending);
	return pending;
}

export const bridgePdfTest = { decodeBase64Url };
