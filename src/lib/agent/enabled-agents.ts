/**
 * Settings → Agent → Common agents enable switch (frontend mirror of
 * `agent_enable_key` / `DEFAULT_ENABLED_AGENTS` in agentero-core).
 *
 * Only enabled agents appear in the Agent sidebar and the composer's Agent
 * picker; the Host applies the same filter to the mobile Bridge list.
 */

/** Switched on for new and migrated registries: built-in Pi, Codex, Claude Code. */
export const DEFAULT_ENABLED_AGENTS = [
	"builtin-pi",
	"codex-acp",
	"claude-acp",
] as const;

/** Template id for catalog / built-in agents, agent id for custom agents. */
export function agentEnableKey(agent: {
	id: string;
	template: string;
}): string {
	return agent.template === "custom" ? agent.id : agent.template;
}

/**
 * `keys` comes from the Host (`enabledAgents`). `undefined` means a response
 * without the field (older Host or a test fixture): nothing is filtered.
 */
export function isAgentEnabled(
	agent: { id: string; template: string },
	keys: readonly string[] | null | undefined,
): boolean {
	if (!keys) return true;
	return keys.includes(agentEnableKey(agent));
}

/** Catalog rows key by template id. */
export function isTemplateEnabled(
	templateId: string,
	keys: readonly string[] | null | undefined,
): boolean {
	if (!keys) return true;
	return keys.includes(templateId);
}
