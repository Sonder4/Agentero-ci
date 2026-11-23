/** The active project's in-panel source control, shared by toolbar and shell actions. */
type SourcePanel = { toggle(): void };
let activePanel: SourcePanel | null = null;

export function registerWritingSourcePanel(panel: SourcePanel): () => void {
	activePanel = panel;
	return () => {
		if (activePanel === panel) activePanel = null;
	};
}

export function hasWritingSourcePanel(): boolean {
	return activePanel !== null;
}

export function toggleWritingSource(): void {
	activePanel?.toggle();
}
