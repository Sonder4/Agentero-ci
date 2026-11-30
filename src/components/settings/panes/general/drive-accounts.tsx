import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import {
	Select,
	SelectContent,
	SelectItem,
	SelectTrigger,
	SelectValue,
} from "@/components/ui/select";
import { notifyError } from "@/lib/core/notify";
import { type DriveAccount, gdriveAccounts } from "@/lib/google-drive/api";

export function useDriveAccounts() {
	const { t } = useTranslation("settings");
	const [accounts, setAccounts] = useState<DriveAccount[]>([]);
	const [loading, setLoading] = useState(true);
	const [revision, setRevision] = useState(0);
	const reload = useCallback(() => {
		setLoading(true);
		setRevision((n) => n + 1);
	}, []);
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
	return { accounts, setAccounts, loading, reload };
}

export function DriveAccountSelect({
	accounts,
	value,
	onChange,
	action,
	disabled,
}: {
	accounts: DriveAccount[];
	value: string;
	onChange: (id: string) => void;
	action: string;
	disabled?: boolean;
}) {
	const { t } = useTranslation("settings");
	const account = accounts.find((item) => item.id === value);
	return (
		<Select
			value={value}
			onValueChange={onChange}
			disabled={disabled || !accounts.length}
		>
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
