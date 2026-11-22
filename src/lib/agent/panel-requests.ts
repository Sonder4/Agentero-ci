/**
 * Requests for the Agent rail from outside the panel (the writing task list).
 * The panel consumes a request with the same handlers as its own header
 * buttons; a request made before the panel mounts waits until it does.
 */

import { createStore } from "zustand/vanilla";

export type AgentPanelRequest =
	| { nonce: number; kind: "new" }
	| { nonce: number; kind: "open"; sessionId: string };

type DistributiveOmit<T, K extends keyof T> = T extends unknown
	? Omit<T, K>
	: never;

export const agentPanelRequestStore = createStore<{
	request: AgentPanelRequest | null;
}>(() => ({ request: null }));

let nonce = 0;

export function requestAgentPanel(
	request: DistributiveOmit<AgentPanelRequest, "nonce">,
): void {
	nonce += 1;
	agentPanelRequestStore.setState({
		request: { ...request, nonce } as AgentPanelRequest,
	});
}

/** Take the pending request, if any. */
export function takeAgentPanelRequest(): AgentPanelRequest | null {
	const { request } = agentPanelRequestStore.getState();
	if (request) agentPanelRequestStore.setState({ request: null });
	return request;
}
