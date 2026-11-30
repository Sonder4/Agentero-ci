import {
	bridgeRelativePath,
	currentBridgeVault,
	invokeVaultRpc,
} from "@/lib/bridge/vault-scope";
import { errorCode } from "@/lib/core/error";

export type PaperMarkKind = "annotation" | "ink";
export type VersionedMark<T> = { id: string; sha256: string; object: T };

export async function listBridgeMarks<T>(path: string, kind: PaperMarkKind) {
	try {
		return await readBridgeMarkPages<T>(path, kind);
	} catch (error) {
		if (errorCode(error) !== "bridge_marks_changed") throw error;
		// Start from page one after a concurrent collection change. A second
		// conflict surfaces to the reader so constant edits cannot loop forever.
		return readBridgeMarkPages<T>(path, kind);
	}
}

async function readBridgeMarkPages<T>(path: string, kind: PaperMarkKind) {
	const paperPath = bridgeRelativePath(path, currentBridgeVault(path));
	const marks = new Map<string, VersionedMark<T>>();
	let offset: number | null = 0;
	let collectionSha256: string | undefined;
	while (offset !== null) {
		const page: {
			items: VersionedMark<T>[];
			collectionSha256: string;
			nextOffset: number | null;
		} = await invokeVaultRpc(path, "paper_marks_list", {
			paperPath,
			kind,
			offset,
			collectionSha256,
		});
		for (const item of page.items) marks.set(item.id, item);
		collectionSha256 = page.collectionSha256;
		if (page.nextOffset !== null && page.nextOffset <= offset)
			throw new Error("Invalid mark page offset");
		offset = page.nextOffset;
	}
	return marks;
}

export async function applyBridgeMark<T>(
	path: string,
	kind: PaperMarkKind,
	id: string,
	object: T | null,
	baseSha256: string | null,
) {
	const paperPath = bridgeRelativePath(path, currentBridgeVault(path));
	return invokeVaultRpc<{
		status: "applied" | "conflict";
		sha256: string | null;
		object: T | null;
	}>(path, "paper_mark_apply", {
		paperPath,
		kind,
		id,
		baseSha256,
		...(object === null ? { action: "remove" } : { action: "upsert", object }),
	});
}
