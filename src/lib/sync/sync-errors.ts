import type { TFunction } from "i18next";

/**
 * Sync errors the settings pane localizes by domain code. The Host message
 * stays the diagnostic (tooltip, logs); the paths are read back from its
 * fixed leading words, which the Rust tests pin:
 *
 * - `sync_unportable_name` (`engine::check_publishable`):
 *   `sync path {path} cannot be stored on every device: …`
 * - `sync_name_collision` (`engine::apply::check_name_collisions`):
 *   `sync paths {a} and {b} differ only in letter case or Unicode form, …`
 */
const UNPORTABLE_PREFIX = /^sync path (.+?) cannot be stored on every device/;
const COLLISION_PREFIX =
	/^sync paths (.+?) and (.+?) differ only in letter case/;

/**
 * Localized text for a sync failure, or `null` when `code` is not one this
 * module knows (the caller then keeps its own mapping or the raw message).
 */
export function localizeSyncError(
	code: string | null | undefined,
	detail: string,
	t: TFunction<"settings">,
): string | null {
	switch (code) {
		case "sync_unportable_name": {
			const file = UNPORTABLE_PREFIX.exec(detail)?.[1];
			return file
				? t("sync.unportableName", { file })
				: t("sync.unportableNameUnknown", { detail });
		}
		case "sync_name_collision": {
			const match = COLLISION_PREFIX.exec(detail);
			return match
				? t("sync.nameCollision", { first: match[1], second: match[2] })
				: t("sync.nameCollisionUnknown", { detail });
		}
		case "sync_remote_unsafe_path":
			return t("sync.remoteUnsafePath", { detail });
		case "git_auth_failed":
			return t("sync.gitAuthFailed", { detail });
		case "git_tls_failed":
			return t("sync.gitTlsFailed", { detail });
		default:
			return null;
	}
}

/** A sync failure as shown: the localized `message`, and the Host's raw `detail`. */
export type SyncErrorText = { message: string; detail: string | null };

/** Localize `detail` by `code`; an unknown code shows the raw detail. */
export function syncErrorText(
	code: string | null | undefined,
	detail: string,
	t: TFunction<"settings">,
): SyncErrorText {
	return { message: localizeSyncError(code, detail, t) ?? detail, detail };
}

/**
 * Hover text: the localized message, then the Host's raw detail unless the
 * two are the same (an unknown code already shows the raw detail).
 */
export function syncErrorTitle({ message, detail }: SyncErrorText): string {
	return detail && detail !== message ? `${message}\n${detail}` : message;
}
