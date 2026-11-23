import { useState } from "react";
import { useTranslation } from "react-i18next";
import {
	SettingsGroup,
	SettingsRow,
} from "@/components/settings/settings-layout";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { isSecretMask } from "@/lib/core/secret-mask";

export type GitHubSettingsBlockProps = {
	configured: boolean;
	account: { login: string; name: string | null } | null;
	status: "idle" | "checking" | "connected" | "failed";
	ghCliAuthenticated: boolean;
	busy: boolean;
	onSave: (token: string) => void;
	onTest: () => void;
	onImportGh: () => void;
	onDisconnect: () => void;
};

/** Connection presentation; the owner handles Host calls and safe error reporting. */
export function GitHubSettingsBlock({
	configured,
	account,
	status,
	ghCliAuthenticated,
	busy,
	onSave,
	onTest,
	onImportGh,
	onDisconnect,
}: GitHubSettingsBlockProps) {
	const { t } = useTranslation("settings");
	const [draft, setDraft] = useState("");
	const statusLabel = t(
		status === "checking"
			? "github.checking"
			: status === "connected" && account
				? "github.connected"
				: status === "failed"
					? "github.unavailable"
					: configured
						? "github.configured"
						: "github.disconnected",
	);
	const canSave = draft.trim().length > 0 && !isSecretMask(draft);

	return (
		<SettingsGroup>
			<SettingsRow
				label={t("github.title")}
				className="flex-wrap gap-2 max-sm:flex-col max-sm:items-stretch"
			>
				<div className="flex flex-wrap items-center gap-2">
					<span
						role="status"
						aria-label={t("github.connectionStatus")}
						data-ui-action="settings.github.status"
						className="text-muted-foreground text-xs"
					>
						{statusLabel}
						{status === "connected" && account ? ` · ${account.login}` : ""}
					</span>
					<Button
						type="button"
						size="sm"
						variant="outline"
						disabled={busy || !configured}
						data-ui-action="settings.github.test"
						onClick={onTest}
					>
						{t("github.test")}
					</Button>
					<Button
						type="button"
						size="sm"
						variant="ghost"
						disabled={busy || !configured}
						data-ui-action="settings.github.disconnect"
						onClick={() => {
							setDraft("");
							onDisconnect();
						}}
					>
						{t("github.disconnect")}
					</Button>
				</div>
			</SettingsRow>
			<SettingsRow
				label={t("github.token")}
				htmlFor="github-access-token"
				className="flex-wrap gap-2 max-sm:flex-col max-sm:items-stretch"
			>
				<form
					className="flex flex-wrap items-center gap-2"
					onSubmit={(event) => {
						event.preventDefault();
						if (busy || !canSave) return;
						const token = draft.trim();
						setDraft("");
						onSave(token);
					}}
				>
					<Input
						id="github-access-token"
						type="password"
						autoComplete="off"
						spellCheck={false}
						value={draft}
						disabled={busy}
						maxLength={4096}
						placeholder={t(
							configured ? "github.tokenSaved" : "github.tokenPlaceholder",
						)}
						className="w-44 max-w-full"
						data-ui-action="settings.github.token"
						onChange={(event) => setDraft(event.target.value)}
					/>
					<Button
						type="submit"
						size="sm"
						variant="outline"
						disabled={busy || !canSave}
						data-ui-action="settings.github.save"
					>
						{t("github.save")}
					</Button>
				</form>
			</SettingsRow>
			<SettingsRow
				label={t("github.ghCli")}
				className="flex-wrap gap-2 max-sm:flex-col max-sm:items-stretch"
			>
				<Button
					type="button"
					size="sm"
					variant="outline"
					disabled={busy || !ghCliAuthenticated}
					data-ui-action="settings.github.importGh"
					onClick={() => {
						setDraft("");
						onImportGh();
					}}
				>
					{t(ghCliAuthenticated ? "github.importGh" : "github.ghUnavailable")}
				</Button>
			</SettingsRow>
		</SettingsGroup>
	);
}
