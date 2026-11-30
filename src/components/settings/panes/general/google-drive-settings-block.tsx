import { useState } from "react";
import { useTranslation } from "react-i18next";
import {
	SettingsGroup,
	SettingsRow,
} from "@/components/settings/settings-layout";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { notifyError, notifySuccess } from "@/lib/core/notify";
import {
	type DriveAccount,
	gdriveConnect,
	gdriveDisconnect,
	gdriveRename,
	gdriveSetMobileAccess,
} from "@/lib/google-drive/api";
import { DriveAccountSelect, useDriveAccounts } from "./drive-accounts";
import { GoogleDriveBrowser } from "./google-drive-browser";

export function GoogleDriveSettingsBlock({
	vaultPath,
}: {
	vaultPath: string | null;
}) {
	const { t } = useTranslation("settings");
	const { accounts, setAccounts, loading, reload } = useDriveAccounts();
	const [configuring, setConfiguring] = useState(false);
	const [clientId, setClientId] = useState("");
	const [clientSecret, setClientSecret] = useState("");
	const [selectedId, setSelectedId] = useState("");
	const [nickname, setNickname] = useState<string | null>(null);
	const [busy, setBusy] = useState(false);
	const selected =
		accounts.find((item) => item.id === selectedId) ?? accounts[0];
	const draft = nickname ?? selected?.nickname ?? "";

	const run = async (operation: () => Promise<void>, failure: string) => {
		setBusy(true);
		try {
			await operation();
		} catch {
			notifyError(failure);
		} finally {
			setBusy(false);
		}
	};
	const upsert = (account: DriveAccount) => {
		setAccounts((current) =>
			current.some((item) => item.id === account.id)
				? current.map((item) => (item.id === account.id ? account : item))
				: [...current, account],
		);
		setSelectedId(account.id);
		setNickname(null);
	};
	const connect = () => {
		const secret = clientSecret.trim();
		setClientSecret("");
		void run(async () => {
			upsert(await gdriveConnect(clientId.trim(), secret));
			setClientId("");
			setConfiguring(false);
			notifySuccess(t("googleDrive.connected"));
		}, t("googleDrive.connectFailed"));
	};

	return (
		<SettingsGroup>
			<SettingsRow
				label={t("googleDrive.title")}
				description={t("googleDrive.setup")}
			>
				<div className="flex items-center gap-2">
					<Button
						type="button"
						size="sm"
						variant="outline"
						disabled={busy}
						aria-expanded={configuring}
						data-ui-action="settings.plugins.googleDrive.configure"
						onClick={() => {
							setClientSecret("");
							setConfiguring(!configuring);
						}}
					>
						{t("googleDrive.configure")}
					</Button>
					<Button
						type="button"
						size="sm"
						variant="ghost"
						disabled={busy || loading}
						data-ui-action="googleDrive.accounts.refresh"
						onClick={reload}
					>
						{t("googleDrive.refresh")}
					</Button>
				</div>
			</SettingsRow>
			{configuring ? (
				<>
					<SettingsRow
						label={t("googleDrive.clientId")}
						htmlFor="google-drive-client-id"
					>
						<Input
							id="google-drive-client-id"
							value={clientId}
							disabled={busy}
							onChange={(event) => setClientId(event.target.value)}
							autoComplete="off"
							spellCheck={false}
							data-ui-action="googleDrive.connect.clientId"
						/>
					</SettingsRow>
					<SettingsRow
						label={t("googleDrive.clientSecret")}
						htmlFor="google-drive-client-secret"
					>
						<Input
							id="google-drive-client-secret"
							type="password"
							value={clientSecret}
							disabled={busy}
							onChange={(event) => setClientSecret(event.target.value)}
							autoComplete="off"
							data-ui-action="googleDrive.connect.clientSecret"
						/>
					</SettingsRow>
					<SettingsRow label={t("googleDrive.connect")}>
						<Button
							type="button"
							size="sm"
							disabled={
								busy || loading || !clientId.trim() || !clientSecret.trim()
							}
							data-ui-action="googleDrive.connect.signIn"
							onClick={connect}
						>
							{t("googleDrive.connect")}
						</Button>
					</SettingsRow>
				</>
			) : null}
			<SettingsRow
				label={t("googleDrive.account")}
				description={loading ? t("googleDrive.loading") : undefined}
			>
				<DriveAccountSelect
					accounts={accounts}
					value={selected?.id ?? ""}
					onChange={(id) => {
						setSelectedId(id);
						setNickname(null);
					}}
					disabled={busy || loading}
					action="googleDrive.accounts.select"
				/>
			</SettingsRow>
			{selected ? (
				<>
					<SettingsRow
						label={t("googleDrive.nickname")}
						htmlFor="google-drive-nickname"
						description={
							selected.status === "expired"
								? t("googleDrive.needsReconnect")
								: undefined
						}
					>
						<div className="flex flex-wrap items-center gap-2">
							<Input
								id="google-drive-nickname"
								className="w-40"
								value={draft}
								disabled={busy || loading}
								onChange={(event) => setNickname(event.target.value)}
								data-ui-action="googleDrive.account.nickname"
							/>
							<Button
								type="button"
								size="sm"
								variant="outline"
								disabled={busy || loading || draft.trim() === selected.nickname}
								data-ui-action="googleDrive.account.rename"
								onClick={() =>
									void run(async () => {
										upsert(await gdriveRename(selected.id, draft.trim()));
									}, t("googleDrive.operationFailed"))
								}
							>
								{t("googleDrive.rename")}
							</Button>
							<Button
								type="button"
								size="sm"
								variant="ghost"
								disabled={busy || loading}
								data-ui-action="googleDrive.account.disconnect"
								onClick={() =>
									void run(async () => {
										await gdriveDisconnect(selected.id);
										setAccounts((items) =>
											items.filter((item) => item.id !== selected.id),
										);
										setSelectedId("");
										setNickname(null);
									}, t("googleDrive.operationFailed"))
								}
							>
								{t("googleDrive.disconnect")}
							</Button>
						</div>
					</SettingsRow>
					<SettingsRow
						label={t("googleDrive.mobileAccess")}
						htmlFor="google-drive-mobile-access"
					>
						<Switch
							id="google-drive-mobile-access"
							checked={selected.mobileAccess}
							disabled={busy || loading}
							data-ui-action="settings.plugins.googleDrive.account.mobileAccess"
							onCheckedChange={(enabled) =>
								void run(async () => {
									upsert(await gdriveSetMobileAccess(selected.id, enabled));
								}, t("googleDrive.operationFailed"))
							}
						/>
					</SettingsRow>
					{selected.status !== "expired" ? (
						<GoogleDriveBrowser
							key={JSON.stringify([selected.id, vaultPath])}
							accountId={selected.id}
							vaultPath={vaultPath}
							disabled={busy || loading}
						/>
					) : null}
				</>
			) : null}
		</SettingsGroup>
	);
}
