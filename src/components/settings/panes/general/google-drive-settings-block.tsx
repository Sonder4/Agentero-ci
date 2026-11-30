import { Ellipsis, Plus } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import {
	SettingsGroup,
	SettingsRow,
} from "@/components/settings/settings-layout";
import { Button } from "@/components/ui/button";
import {
	DropdownMenu,
	DropdownMenuContent,
	DropdownMenuItem,
	DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { notifyError, notifySuccess } from "@/lib/core/notify";
import {
	type DriveAccount,
	gdriveConnect,
	gdriveConnectFailureKey,
	gdriveDisconnect,
	gdriveHasBuiltinClient,
	gdriveRename,
	gdriveSetMobileAccess,
} from "@/lib/google-drive/api";
import { useDriveAccounts } from "./drive-accounts";

export function GoogleDriveSettingsBlock() {
	const { t } = useTranslation("settings");
	const { accounts, setAccounts, loading, reload } = useDriveAccounts();
	// `null` until the host reports whether this build ships a Google client.
	const [builtinClient, setBuiltinClient] = useState<boolean | null>(null);
	const [configuring, setConfiguring] = useState(false);
	const [clientId, setClientId] = useState("");
	const [clientSecret, setClientSecret] = useState("");
	const [selectedId, setSelectedId] = useState("");
	const [nickname, setNickname] = useState<string | null>(null);
	const [busy, setBusy] = useState(false);
	useEffect(() => {
		let alive = true;
		void gdriveHasBuiltinClient()
			.then((has) => {
				if (alive) setBuiltinClient(has);
			})
			.catch(() => {
				// An unreadable flag behaves like "no built-in client": the pane
				// keeps the own-credentials path available.
				if (alive) setBuiltinClient(false);
			});
		return () => {
			alive = false;
		};
	}, []);
	const selected =
		accounts.find((item) => item.id === selectedId) ?? accounts[0];
	const draft = nickname ?? selected?.nickname ?? "";

	const run = async (
		operation: () => Promise<void>,
		failure: string | ((error: unknown) => string),
	) => {
		setBusy(true);
		try {
			await operation();
		} catch (error) {
			notifyError(typeof failure === "string" ? failure : failure(error));
		} finally {
			setBusy(false);
		}
	};
	const connectFailure = (error: unknown) => t(gdriveConnectFailureKey(error));
	const upsert = (account: DriveAccount) => {
		setAccounts((current) =>
			current.some((item) => item.id === account.id)
				? current.map((item) => (item.id === account.id ? account : item))
				: [...current, account],
		);
		setSelectedId(account.id);
		setNickname(null);
	};
	/** One-click connect through the host's built-in Google client. */
	const connectOneClick = () => {
		void run(async () => {
			upsert(await gdriveConnect());
			setConfiguring(false);
			notifySuccess(t("googleDrive.connected"));
		}, connectFailure);
	};
	/** Connect with the user's own OAuth client (advanced / legacy path). */
	const connectWithOwnClient = () => {
		const secret = clientSecret.trim();
		setClientSecret("");
		void run(async () => {
			upsert(await gdriveConnect(clientId.trim(), secret));
			setClientId("");
			setConfiguring(false);
			notifySuccess(t("googleDrive.connected"));
		}, connectFailure);
	};

	return (
		<SettingsGroup>
			<SettingsRow
				label={t("googleDrive.title")}
				description={
					builtinClient
						? t("googleDrive.setupOneClick")
						: t("googleDrive.setupNoBuiltin")
				}
			>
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
			</SettingsRow>
			<h3 className="px-4 pt-3 font-medium text-sm">
				{t("googleDrive.connectedAccounts")}
			</h3>
			{accounts.length ? (
				<ul className="divide-y px-4">
					{accounts.map((account) => (
						<li key={account.id} className="flex items-center gap-2 py-1">
							<Button
								type="button"
								variant="ghost"
								className="h-auto min-w-0 flex-1 justify-start px-2 py-2 text-start"
								aria-pressed={selected?.id === account.id}
								data-ui-action={`googleDrive.accounts.select.${account.id}`}
								disabled={busy || loading}
								onClick={() => {
									setSelectedId(account.id);
									setNickname(null);
								}}
							>
								<span
									aria-hidden="true"
									className="grid size-8 shrink-0 place-items-center rounded-full bg-muted"
								>
									{Array.from(
										account.nickname || account.label,
									)[0]?.toUpperCase()}
								</span>
								<span className="min-w-0">
									{account.nickname ? (
										<span className="block truncate">{account.nickname}</span>
									) : null}
									<span className="block truncate">{account.label}</span>
									{account.status === "expired" ? (
										<span className="block text-muted-foreground text-xs">
											{t("googleDrive.accountExpired")}
										</span>
									) : null}
								</span>
							</Button>
							<DropdownMenu>
								<DropdownMenuTrigger asChild>
									<Button
										type="button"
										variant="ghost"
										size="icon"
										aria-label={t("googleDrive.accountMenu", {
											account: account.label,
										})}
										data-ui-action={`googleDrive.account.menu.${account.id}`}
										disabled={busy || loading}
									>
										<Ellipsis aria-hidden="true" />
									</Button>
								</DropdownMenuTrigger>
								<DropdownMenuContent align="end">
									<DropdownMenuItem
										data-ui-action={`googleDrive.account.reconnect.${account.id}`}
										onSelect={() => {
											if (builtinClient === false) {
												setConfiguring(true);
											} else {
												connectOneClick();
											}
										}}
									>
										{t("googleDrive.reauthorize")}
									</DropdownMenuItem>
									<DropdownMenuItem
										data-ui-action={`googleDrive.account.disconnect.${account.id}`}
										onSelect={() =>
											void run(async () => {
												await gdriveDisconnect(account.id);
												setAccounts((items) =>
													items.filter((item) => item.id !== account.id),
												);
												if (selected?.id === account.id) {
													setSelectedId("");
													setNickname(null);
												}
											}, t("googleDrive.operationFailed"))
										}
									>
										{t("googleDrive.disconnect")}
									</DropdownMenuItem>
								</DropdownMenuContent>
							</DropdownMenu>
						</li>
					))}
				</ul>
			) : (
				<p role="status" className="px-4 py-2 text-muted-foreground text-sm">
					{t(loading ? "googleDrive.loading" : "googleDrive.noAccountsYet")}
				</p>
			)}
			<div className="px-4 pb-3">
				<Button
					type="button"
					variant="ghost"
					className="w-full justify-start"
					disabled={busy || loading || builtinClient === null}
					data-ui-action="settings.plugins.googleDrive.connect"
					onClick={connectOneClick}
				>
					<Plus aria-hidden="true" />
					{t(
						accounts.length
							? "googleDrive.connectAnother"
							: "googleDrive.connectGoogleAccount",
					)}
				</Button>
				<p className="mt-1 text-muted-foreground text-xs">
					{t("googleDrive.connectedAccountsHint")}
				</p>
			</div>
			{builtinClient === false || configuring ? (
				<SettingsRow
					label={t("googleDrive.useOwnClient")}
					description={t("googleDrive.useOwnClientHint")}
				>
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
				</SettingsRow>
			) : null}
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
							onClick={connectWithOwnClient}
						>
							{t("googleDrive.connect")}
						</Button>
					</SettingsRow>
				</>
			) : null}
			{selected ? (
				<>
					<SettingsRow
						label={t("googleDrive.nickname")}
						htmlFor="google-drive-nickname"
						description={
							selected.status === "expired"
								? t(
										selected.expiredReason === "clientChanged"
											? "googleDrive.expiredClientChanged"
											: selected.expiredReason === "missingToken"
												? "googleDrive.expiredMissingToken"
												: selected.expiredReason === "clientRejected"
													? "googleDrive.expiredClientRejected"
													: "googleDrive.needsReconnect",
									)
								: selected.scopeStale
									? t("googleDrive.scopeStale")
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
					{accounts.some((account) => account.status === "connected") ? (
						<p className="text-sm text-muted-foreground">
							{t("googleDrive.sidebarHint")}
						</p>
					) : null}
				</>
			) : null}
		</SettingsGroup>
	);
}
