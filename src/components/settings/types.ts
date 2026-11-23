export type SettingsSection =
	| "plugins"
	| "general"
	| "activity"
	| "appearance"
	| "agent"
	| "skills"
	| "mcp"
	| "translate"
	| "layout"
	| "experimental"
	| "doctor"
	| "keyboard"
	| "remote-access"
	| "sync"
	| "about";

/** Which machine the Agent catalog / probe targets. */
export type SettingsHostContext =
	| { kind: "local" }
	| {
			kind: "remote";
			label: string;
			sessionId: string;
			host: string;
			remotePath: string;
	  };
