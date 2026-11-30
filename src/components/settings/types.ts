/** Every settings section; `SettingsSection` is derived from this list. */
export const SETTINGS_SECTIONS = [
	"plugins",
	"general",
	"activity",
	"appearance",
	"agent",
	"skills",
	"mcp",
	"translate",
	"layout",
	"experimental",
	"doctor",
	"keyboard",
	"remote-access",
	"computer-access",
	"sync",
	"about",
] as const;

export type SettingsSection = (typeof SETTINGS_SECTIONS)[number];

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
