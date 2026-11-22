/**
 * Prompts queued into the main Agent rail from outside it (the writing magic
 * pen). The rail adds them to its waitlist, which sends at once when the open
 * conversation is idle, as a typed message would. Prompts made before the
 * rail mounts wait for it.
 */

import { createStore } from "zustand/vanilla";
import type { SelectionContext } from "@/lib/agent/selection-store";

export type RailPrompt = {
	text: string;
	selections: SelectionContext[];
};

export const railPromptStore = createStore<{ pending: RailPrompt[] }>(() => ({
	pending: [],
}));

export function queueRailPrompt(prompt: RailPrompt): void {
	railPromptStore.setState((state) => ({
		pending: [...state.pending, prompt],
	}));
}

/** Take every waiting prompt. */
export function takeRailPrompts(): RailPrompt[] {
	const { pending } = railPromptStore.getState();
	if (pending.length) railPromptStore.setState({ pending: [] });
	return pending;
}
