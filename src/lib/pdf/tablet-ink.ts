import { applyBridgeMark, listBridgeMarks } from "@/lib/bridge/marks";
import { isBridgeVaultPath } from "@/lib/bridge/vault-scope";
import { joinPath } from "@/lib/core/path";
import { readVaultFile, vaultPathExists, writeVaultFile } from "@/lib/vault/fs";

export type InkPoint = { x: number; y: number; pressure: number; tilt: number };
export type InkStroke = {
	id: string;
	page: number;
	color: number;
	points: InkPoint[];
};
export type InkEntry = { stroke: InkStroke; version: string | null };

export const INK_FILE = "tablet-ink.json";
export const INK_COLOR = 0xffffd54f;

export function paperInkPath(paper: string): string {
	return joinPath(paper, `marks/${INK_FILE}`);
}

export async function readPaperInk(paper: string): Promise<InkEntry[]> {
	if (isBridgeVaultPath(paper)) {
		const items = await listBridgeMarks<InkStroke>(paper, "ink");
		return [...items.values()].map(({ object, sha256 }) => ({
			stroke: object,
			version: sha256,
		}));
	}
	const canonical = paperInkPath(paper);
	const path = (await vaultPathExists(canonical))
		? canonical
		: joinPath(paper, INK_FILE);
	if (path !== canonical && !(await vaultPathExists(path))) return [];
	const strokes: InkStroke[] = JSON.parse(await readVaultFile(path));
	if (!Array.isArray(strokes)) throw new Error(INK_FILE);
	return strokes.map((stroke) => ({ stroke, version: null }));
}

const writes = new Map<string, Promise<unknown>>();

export async function changePaperInk(
	paper: string,
	stroke: InkStroke,
	remove: boolean,
	version: string | null,
): Promise<{ conflict: boolean }> {
	if (isBridgeVaultPath(paper)) {
		const result = await applyBridgeMark(
			paper,
			"ink",
			stroke.id,
			remove ? null : stroke,
			version,
		);
		return { conflict: result.status === "conflict" };
	}
	const write = (writes.get(paper) ?? Promise.resolve())
		.catch(() => undefined)
		.then(async () => {
			const previous = await readPaperInk(paper);
			const strokes = previous
				.map((entry) => entry.stroke)
				.filter((entry) => entry.id !== stroke.id);
			if (!remove) strokes.push(stroke);
			await writeVaultFile(paperInkPath(paper), JSON.stringify(strokes));
		});
	writes.set(paper, write);
	try {
		await write;
	} finally {
		if (writes.get(paper) === write) writes.delete(paper);
	}
	return { conflict: false };
}
