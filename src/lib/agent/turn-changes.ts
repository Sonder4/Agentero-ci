import { diffLines } from "diff";
import type { AgentPart } from "@/lib/agent/chat-state";
import type { AgentToolChange } from "@/lib/core/bindings";
import { normalizePath } from "@/lib/core/path";

export function summarizeTurnChanges(parts: AgentPart[]) {
	const files = new Map<string, AgentToolChange>();
	for (const part of parts) {
		if (part.type !== "tool" || part.tool.status !== "completed") continue;
		for (const change of part.tool.changes ?? []) {
			const path = normalizePath(change.path);
			const first = files.get(path);
			files.set(
				path,
				first
					? {
							...change,
							oldText: first.oldText,
							truncated: first.truncated || change.truncated,
						}
					: change,
			);
		}
	}
	return [...files.values()].flatMap((change) => {
		const before = change.oldText ?? "";
		const after = change.newText;
		if (!change.truncated && before === after) return [];
		let offset = 0;
		const diff = diffLines(before, after, {
			stripTrailingCr: true,
			maxEditLength: 1200,
			timeout: 25,
		})?.map((part) => {
			const key = offset;
			offset += part.value.length;
			return { ...part, key };
		});
		const added =
			diff?.reduce((count, part) => count + (part.added ? part.count : 0), 0) ??
			0;
		const removed =
			diff?.reduce(
				(count, part) => count + (part.removed ? part.count : 0),
				0,
			) ?? 0;
		return [
			{ ...change, diff, added, removed, partial: change.truncated || !diff },
		];
	});
}
