import { type SetStateAction, useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import {
	Select,
	SelectContent,
	SelectItem,
	SelectTrigger,
	SelectValue,
} from "@/components/ui/select";
import { notifyError } from "@/lib/core/notify";
import {
	type DriveAccount,
	gdriveAccounts,
	gdriveConnect,
	gdriveConnectFailureKey,
} from "@/lib/google-drive/api";

const accountChanges = new EventTarget();

export function useDriveAccounts() {
	const { t } = useTranslation("settings");
	const [accounts, setAccounts] = useState<DriveAccount[]>([]);
	const [loading, setLoading] = useState(true);
	const [revision, setRevision] = useState(0);
	const reload = useCallback(() => {
		setLoading(true);
		setRevision((n) => n + 1);
	}, []);
	const updateAccounts = (next: SetStateAction<DriveAccount[]>) => {
		setAccounts(next);
		accountChanges.dispatchEvent(
			new CustomEvent("changed", { detail: reload }),
		);
	};
	useEffect(() => {
		const onChange = (event: Event) => {
			if ((event as CustomEvent).detail !== reload) reload();
		};
		accountChanges.addEventListener("changed", onChange);
		return () => accountChanges.removeEventListener("changed", onChange);
	}, [reload]);
	// biome-ignore lint/correctness/useExhaustiveDependencies: revision requests a new read
	useEffect(() => {
		let active = true;
		void gdriveAccounts().then(
			(next) => {
				if (!active) return;
				setAccounts(next);
				setLoading(false);
			},
			() => {
				if (!active) return;
				setLoading(false);
				notifyError(t("googleDrive.accountsFailed"));
			},
		);
		return () => {
			active = false;
		};
	}, [revision, t]);
	return { accounts, setAccounts: updateAccounts, loading, reload };
}

export function SyncDriveAccountSelect({
	onConnected,
	...selectProps
}: Omit<Parameters<typeof DriveAccountSelect>[0], "onConnect"> & {
	onConnected: (account: DriveAccount) => void;
}) {
	const { t } = useTranslation("settings");
	const [connecting, setConnecting] = useState(false);
	const connect = async () => {
		setConnecting(true);
		try {
			onConnected(await gdriveConnect());
		} catch (error) {
			notifyError(t(gdriveConnectFailureKey(error)));
		} finally {
			setConnecting(false);
		}
	};
	return (
		<DriveAccountSelect
			{...selectProps}
			disabled={selectProps.disabled || connecting}
			onConnect={() => void connect()}
		/>
	);
}

function DriveAccountSelect({
	accounts,
	value,
	onChange,
	onConnect,
	action,
	disabled,
}: {
	accounts: DriveAccount[];
	value: string;
	onChange: (id: string) => void;
	onConnect: () => void;
	action: string;
	disabled?: boolean;
}) {
	const { t } = useTranslation("settings");
	if (!accounts.length) {
		return (
			<Button
				type="button"
				variant="outline"
				disabled={disabled}
				data-ui-action="settings.sync.googleDrive.connect"
				onClick={onConnect}
			>
				{t("googleDrive.connectGoogleAccount")}
			</Button>
		);
	}
	const account = accounts.find((item) => item.id === value);
	return (
		<Select value={value} onValueChange={onChange} disabled={disabled}>
			<SelectTrigger
				className="w-full min-w-0 sm:w-64"
				aria-label={t("googleDrive.account")}
				data-ui-action={action}
			>
				<SelectValue placeholder={t("googleDrive.selectAccount")}>
					{account
						? accountLabel(account)
						: value
							? t("googleDrive.accountUnavailable")
							: undefined}
				</SelectValue>
			</SelectTrigger>
			<SelectContent>
				{accounts.map((item) => (
					<SelectItem
						key={item.id}
						value={item.id}
						data-ui-action={`${action}.${item.id}`}
					>
						{accountLabel(item)}
					</SelectItem>
				))}
			</SelectContent>
		</Select>
	);
}

function accountLabel(account: DriveAccount) {
	return account.nickname
		? `${account.nickname} (${account.label})`
		: account.label;
}
