import { CloudDownload, Folder, Plus } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import {
	Dialog,
	DialogContent,
	DialogDescription,
	DialogHeader,
	DialogTitle,
	DialogTrigger,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { bridgeRpc } from "@/lib/bridge/client";
import { bridgeErrorMessage } from "@/lib/bridge/errors";
import {
	outcomeUnknownMessage,
	withOperationId,
} from "@/lib/bridge/operations";
import type {
	DriveAccount,
	DriveFile,
	DrivePage,
	DriveScope,
} from "@/lib/core/bindings";
import { logger } from "@/lib/core/logger";
import { notifyError } from "@/lib/core/notify";
import { DRIVE_SCOPES, driveScopeLabelKey } from "@/lib/google-drive/scope";

export function MobileDrive({
	connected,
	vaultKey,
	onImported,
}: {
	connected: boolean;
	/** The paired computer and its Vault; part of each import's operation key. */
	vaultKey?: string;
	onImported: () => Promise<void>;
}) {
	const { t } = useTranslation("mobile");
	const [open, setOpen] = useState(false);
	return (
		<Dialog open={open && connected} onOpenChange={setOpen}>
			<DialogTrigger asChild>
				<Button
					type="button"
					variant="ghost"
					size="icon-sm"
					className="size-9"
					aria-label={t("drive.title")}
					data-ui-action="mobile.drive.open"
					disabled={!connected}
				>
					<CloudDownload className="size-4" aria-hidden />
				</Button>
			</DialogTrigger>
			<DialogContent
				className="max-h-[80dvh] overflow-y-auto"
				showCloseButton={false}
			>
				<DialogHeader>
					<DialogTitle>{t("drive.title")}</DialogTitle>
					<DialogDescription>{t("drive.description")}</DialogDescription>
				</DialogHeader>
				{open && connected ? (
					<DriveFiles
						vaultKey={vaultKey}
						onImported={async () => {
							try {
								await onImported();
							} catch {
								// The computer already imported the file. A stale list is
								// fixed by the next refresh; reporting "import failed" would
								// invite a second import.
								logger.debug("mobile drive: refresh after import failed");
							}
							setOpen(false);
						}}
					/>
				) : null}
				<Button
					type="button"
					variant="outline"
					data-ui-action="mobile.drive.close"
					onClick={() => setOpen(false)}
				>
					{t("drive.close")}
				</Button>
			</DialogContent>
		</Dialog>
	);
}

/** Drive accounts, folders and PDF import over the bridge (phone and tablet). */
export function DriveFiles({
	initialAccounts,
	vaultKey = "",
	onImported,
}: {
	/** Accounts the caller just fetched; skips the first `gdrive_accounts`. */
	initialAccounts?: DriveAccount[];
	/**
	 * The Vault the file goes into. A retry of the same file keeps its
	 * operation id only within that Vault; the desktop keys results by Vault
	 * as well, so this is a second guard.
	 */
	vaultKey?: string;
	onImported: () => Promise<void>;
}) {
	const { t } = useTranslation("mobile");
	// Read once on mount: a new seed comes with a new key (a new computer).
	const [seeded] = useState(() => initialAccounts !== undefined);
	const [accounts, setAccounts] = useState<DriveAccount[] | null>(
		initialAccounts ?? null,
	);
	const [accountId, setAccountId] = useState(() =>
		initialAccounts?.length === 1 ? initialAccounts[0].id : "",
	);
	const [trail, setTrail] = useState<DriveFile[]>([]);
	const [scope, setScope] = useState<DriveScope>("myDrive");
	const [draft, setDraft] = useState("");
	const [search, setSearch] = useState("");
	const [page, setPage] = useState<DrivePage | null>(null);
	const [busy, setBusy] = useState(false);
	const folderId = trail.at(-1)?.id ?? null;
	const failed = t("drive.failed");

	useEffect(() => {
		if (seeded) return;
		let active = true;
		void bridgeRpc<DriveAccount[]>("gdrive_accounts").then(
			(items) => {
				if (!active) return;
				setAccounts(items);
				if (items.length === 1) setAccountId(items[0].id);
			},
			() => {
				if (!active) return;
				setAccounts([]);
				notifyError(failed);
			},
		);
		return () => {
			active = false;
		};
	}, [failed, seeded]);

	useEffect(() => {
		if (!accountId) return;
		let active = true;
		setPage(null);
		setBusy(true);
		void bridgeRpc<DrivePage>("gdrive_list", {
			accountId,
			folderId,
			search,
			scope,
		})
			.then((result) => {
				if (active) setPage(result);
			})
			.catch(() => {
				if (active) notifyError(failed);
			})
			.finally(() => {
				if (active) setBusy(false);
			});
		return () => {
			active = false;
		};
	}, [accountId, failed, folderId, search, scope]);

	const run = async (action: () => Promise<void>) => {
		setBusy(true);
		try {
			await action();
		} catch (error) {
			// Busy, not sent and the other known Bridge errors get their own
			// sentence; only an unexplained failure says "failed".
			notifyError(
				outcomeUnknownMessage(error) ?? bridgeErrorMessage(error) ?? failed,
			);
		} finally {
			setBusy(false);
		}
	};

	if (accounts === null) return <p role="status">{t("drive.loading")}</p>;
	if (!accounts.length) return <p role="status">{t("drive.noAccounts")}</p>;

	return (
		<div className="min-w-0 space-y-3">
			<select
				aria-label={t("drive.account")}
				data-ui-action="mobile.drive.account"
				className="h-10 w-full rounded-md border bg-background px-3"
				value={accountId}
				disabled={busy}
				onChange={(event) => {
					setTrail([]);
					setDraft("");
					setSearch("");
					setAccountId(event.target.value);
				}}
			>
				<option value="" disabled>
					{t("drive.account")}
				</option>
				{accounts.map((account) => (
					<option key={account.id} value={account.id}>
						{account.nickname || account.label}
					</option>
				))}
			</select>
			{accountId ? (
				<>
					<fieldset className="m-0 flex flex-wrap gap-1 border-0 p-0">
						<legend className="sr-only">{t("drive.scope.label")}</legend>
						{DRIVE_SCOPES.map((entry) => (
							<Button
								key={entry}
								type="button"
								size="sm"
								variant={entry === scope ? "secondary" : "ghost"}
								aria-pressed={entry === scope}
								disabled={busy}
								data-ui-action={`mobile.drive.scope.${entry}`}
								onClick={() => {
									setScope(entry);
									setTrail([]);
									setDraft("");
									setSearch("");
								}}
							>
								{t(`drive.${driveScopeLabelKey(entry)}`)}
							</Button>
						))}
					</fieldset>
					<form
						className="flex gap-2"
						onSubmit={(event) => {
							event.preventDefault();
							if (!busy) setSearch(draft.trim());
						}}
					>
						<Input
							className="min-w-0 text-base"
							value={draft}
							onChange={(event) => setDraft(event.target.value)}
							aria-label={t("drive.search")}
							data-ui-action="mobile.drive.query"
						/>
						<Button
							type="submit"
							variant="outline"
							disabled={busy}
							data-ui-action="mobile.drive.search"
						>
							{t("drive.search")}
						</Button>
					</form>
					{trail.length ? (
						<Button
							type="button"
							variant="ghost"
							disabled={busy}
							data-ui-action="mobile.drive.back"
							onClick={() => setTrail(trail.slice(0, -1))}
						>
							{t("drive.back")}
						</Button>
					) : null}
					{busy ? <p role="status">{t("drive.loading")}</p> : null}
					{page && !page.files.length ? <p>{t("drive.empty")}</p> : null}
					<ul className="divide-y">
						{page?.files.map((file) => {
							const folder =
								file.mimeType === "application/vnd.google-apps.folder";
							const pdf = file.mimeType === "application/pdf";
							if (!folder && !pdf) return null;
							return (
								<li key={file.id}>
									<Button
										type="button"
										variant="ghost"
										className="h-11 w-full justify-start"
										disabled={busy}
										data-ui-action={
											folder
												? "mobile.drive.folder.open"
												: "mobile.drive.pdf.import"
										}
										aria-label={t(
											folder ? "drive.openFolder" : "drive.import",
											{ name: file.name },
										)}
										onClick={() => {
											if (folder) {
												setTrail([...trail, file]);
												setSearch("");
												setDraft("");
											} else {
												void run(async () => {
													await withOperationId(
														`gdrive_import:${vaultKey}:${accountId}:${file.id}`,
														(operationId) =>
															bridgeRpc<string>("gdrive_import", {
																accountId,
																fileId: file.id,
																operationId,
															}),
													);
													await onImported();
												});
											}
										}}
									>
										{folder ? <Folder aria-hidden /> : <Plus aria-hidden />}
										<span className="truncate">{file.name}</span>
									</Button>
								</li>
							);
						})}
					</ul>
					{page?.nextPageToken ? (
						<Button
							type="button"
							variant="outline"
							disabled={busy}
							data-ui-action="mobile.drive.more"
							onClick={() =>
								void run(async () => {
									const next = await bridgeRpc<DrivePage>("gdrive_list", {
										accountId,
										folderId,
										search,
										scope,
										pageToken: page.nextPageToken,
									});
									setPage({ ...next, files: [...page.files, ...next.files] });
								})
							}
						>
							{t("drive.more")}
						</Button>
					) : null}
				</>
			) : null}
		</div>
	);
}
