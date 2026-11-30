/**
 * Google Drive import on the tablet workspace.
 *
 * The tablet reuses the desktop shell, but its Vault lives on the paired
 * computer, so the desktop Drive browser (Settings → General, local OAuth
 * tokens) does not apply. This entry reuses the phone's Drive panel, which
 * talks to the computer over the bridge (`gdrive_accounts`, `gdrive_list`,
 * `gdrive_import`). The computer only lists accounts whose "allow paired
 * devices" switch is on and checks the switch again on every list / import,
 * so the entry stays hidden while no account is shared.
 */

import { CloudDownload } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { DriveFiles } from "@/components/mobile/mobile-drive";
import { Button } from "@/components/ui/button";
import {
	Dialog,
	DialogContent,
	DialogDescription,
	DialogHeader,
	DialogTitle,
} from "@/components/ui/dialog";
import { bridgeRpc } from "@/lib/bridge/client";
import { isBridgeVaultPath } from "@/lib/bridge/vault-scope";
import type { DriveAccount } from "@/lib/core/bindings";
import { logger } from "@/lib/core/logger";
import { isTabletWorkspace } from "@/lib/core/tauri";
import { refreshLibrary } from "@/lib/paper/library-store";
import { getVaultPath, refreshTree } from "@/lib/vault/store";

/** Drive import applies to the tablet while it shows the paired Vault. */
export function tabletDriveEligible(
	vaultPath: string | null,
): vaultPath is string {
	return isTabletWorkspace() && isBridgeVaultPath(vaultPath);
}

/**
 * The Drive accounts a paired computer shares, as last checked for
 * `vaultPath` at `checkedAt` (ms). The dialog starts from them instead of
 * asking again while they are recent (TABLET_DRIVE_SEED_MAX_AGE_MS).
 */
export type TabletDriveSeed = {
	vaultPath: string;
	accounts: DriveAccount[];
	checkedAt: number;
};

/**
 * How long the popover's check stands in for the dialog's own. Past this, the
 * popover may have stayed open while the computer turned mobile access off or
 * lost the account; asking again shows "no accounts" instead of a failed list.
 */
export const TABLET_DRIVE_SEED_MAX_AGE_MS = 30_000;

/**
 * The accounts the paired computer shares with paired devices, or null while
 * it shares none or has not answered yet. Checked each time `open` turns true
 * (the import popover opens), so flipping the switch on the computer shows /
 * hides the entry without reconnecting.
 */
export function useTabletDriveAvailable(
	vaultPath: string | null,
	open: boolean,
): TabletDriveSeed | null {
	const [available, setAvailable] = useState<TabletDriveSeed | null>(null);
	useEffect(() => {
		if (!open || !tabletDriveEligible(vaultPath)) return;
		// Forget the last answer: the switch may have changed on the computer,
		// so the entry stays hidden until this check returns.
		setAvailable(null);
		let active = true;
		void bridgeRpc<DriveAccount[]>("gdrive_accounts").then(
			(accounts) => {
				if (active)
					setAvailable({ vaultPath, accounts, checkedAt: Date.now() });
			},
			() => {
				// An older computer without Drive RPCs, or the link dropped.
				if (active)
					setAvailable({ vaultPath, accounts: [], checkedAt: Date.now() });
			},
		);
		return () => {
			active = false;
		};
	}, [open, vaultPath]);
	return tabletDriveEligible(vaultPath) &&
		available?.vaultPath === vaultPath &&
		available.accounts.length > 0
		? available
		: null;
}

/** "Google Drive" next to "Import PDF" in the import popover. */
export function TabletDriveButton({
	vaultPath,
	open,
	disabled,
	onOpen,
}: {
	vaultPath: string | null;
	/** The import popover is open (triggers the availability check). */
	open: boolean;
	disabled?: boolean;
	/** Gets the accounts just checked, for TabletDriveDialog's `seed`. */
	onOpen: (seed: TabletDriveSeed) => void;
}) {
	const { t } = useTranslation("mobile");
	const available = useTabletDriveAvailable(vaultPath, open);
	if (!available) return null;
	return (
		<Button
			type="button"
			variant="ghost"
			size="icon-xs"
			disabled={disabled}
			aria-label={t("drive.title")}
			title={t("drive.title")}
			data-ui-action="vault.paper.importDrive"
			onClick={() => onOpen(available)}
		>
			<CloudDownload className="size-3.5" />
		</Button>
	);
}

/** Browse the shared Drive accounts and import PDFs into the paired Vault. */
export function TabletDriveDialog({
	vaultPath,
	seed,
	open,
	onOpenChange,
}: {
	vaultPath: string;
	/** Accounts the import popover checked; used only for `vaultPath` while recent. */
	seed?: TabletDriveSeed | null;
	open: boolean;
	onOpenChange: (open: boolean) => void;
}) {
	const { t } = useTranslation("mobile");
	return (
		<Dialog open={open} onOpenChange={onOpenChange}>
			<DialogContent
				className="max-h-[80dvh] overflow-y-auto"
				showCloseButton={false}
				data-tablet-drive
			>
				<DialogHeader>
					<DialogTitle>{t("drive.title")}</DialogTitle>
					<DialogDescription>{t("drive.description")}</DialogDescription>
				</DialogHeader>
				{open ? (
					<DriveFiles
						// Another paired computer: start over with its accounts instead
						// of keeping the previous computer's account and folder.
						key={vaultPath}
						vaultKey={vaultPath}
						initialAccounts={
							seed?.vaultPath === vaultPath &&
							Date.now() - seed.checkedAt < TABLET_DRIVE_SEED_MAX_AGE_MS
								? seed.accounts
								: undefined
						}
						onImported={async () => {
							try {
								if (getVaultPath() === vaultPath) {
									await Promise.all([
										refreshLibrary(),
										refreshTree(vaultPath, { quiet: true }),
									]);
								}
							} catch {
								// The computer already imported the file. A stale list is
								// fixed by the next refresh; reporting "import failed" would
								// invite a second import.
								logger.debug("tablet drive: refresh after import failed");
							}
							onOpenChange(false);
						}}
					/>
				) : null}
				<Button
					type="button"
					variant="outline"
					data-ui-action="vault.paper.importDrive.close"
					onClick={() => onOpenChange(false)}
				>
					{t("drive.close")}
				</Button>
			</DialogContent>
		</Dialog>
	);
}
