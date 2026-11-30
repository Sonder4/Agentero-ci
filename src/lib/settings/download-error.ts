import i18n from "@/i18n";
import { errorText } from "@/lib/core/error";
import { isLikelyNetworkFailure, notifyError } from "@/lib/core/notify";
import { settingsSectionOnThisDevice } from "@/lib/shell/settings-sections";
import { openSettingsWindow } from "@/lib/shell/settings-window";

// The updater plugin and CLI Host can flatten reqwest's transport errors.
const TRANSPORT_ERROR_RE =
	/\berror sending request for url\b|\brequest or response body error\b|^download body error:/i;

export function notifyReleaseDownloadError(
	message: string,
	error: unknown,
	description?: string,
): void {
	const reason = errorText(error);
	if (TRANSPORT_ERROR_RE.test(reason) || isLikelyNetworkFailure(reason)) {
		notifyError(i18n.t("settings:about.downloadNetworkError.title"), {
			// The phone has no settings screen, and its own network is not fixed
			// by the computer's proxy: the message alone there.
			action: settingsSectionOnThisDevice("general")
				? {
						label: i18n.t("settings:about.downloadNetworkError.openSettings"),
						onClick: () => openSettingsWindow("general"),
					}
				: undefined,
		});
		return;
	}
	notifyError(message, { description });
}
