import type { DriveScope } from "@/lib/core/bindings";

export type { DriveScope };

/**
 * The browser's start entries, in display order. Each one only decides what
 * shows while no folder is open; folders and searches reach every drive the
 * account can see.
 */
export const DRIVE_SCOPES = [
	"myDrive",
	"sharedWithMe",
	"sharedDrives",
] as const satisfies readonly DriveScope[];

/** i18n key suffix and `data-ui-action` suffix share the scope's name. */
export function driveScopeLabelKey(scope: DriveScope) {
	return `scope.${scope}` as const;
}
