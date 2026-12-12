import { readJsonStorage, writeJsonStorage } from "@/lib/core/storage";

export type SessionPaper = { vault: string; id: string };
export type PaperSession = {
	agentId: string;
	providerSessionId: string;
	title: string;
	agentName: string;
	startedAt: string;
};

function paperSessionsKey(paper: SessionPaper): string {
	return "agentero.paperSessions.v1:" + JSON.stringify([paper.vault, paper.id]);
}

export function readPaperSessions(paper: SessionPaper): PaperSession[] {
	const stored = readJsonStorage<unknown>(paperSessionsKey(paper), []);
	if (!Array.isArray(stored)) return [];
	return stored.filter(
		(row): row is PaperSession =>
			row != null &&
			typeof row.agentId === "string" &&
			typeof row.providerSessionId === "string" &&
			typeof row.title === "string" &&
			typeof row.agentName === "string" &&
			typeof row.startedAt === "string",
	);
}

export function rememberPaperSession(
	paper: SessionPaper,
	session: PaperSession,
): void {
	const others = readPaperSessions(paper).filter(
		(row) =>
			row.agentId !== session.agentId ||
			row.providerSessionId !== session.providerSessionId,
	);
	writeJsonStorage(paperSessionsKey(paper), [session, ...others].slice(0, 100));
}
