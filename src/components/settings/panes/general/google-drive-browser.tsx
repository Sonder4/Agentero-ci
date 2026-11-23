import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { SettingsRow } from "@/components/settings/settings-layout";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { notifyError, notifySuccess } from "@/lib/core/notify";
import {
	DRIVE_FOLDER_MIME,
	type DriveFile,
	driveFileActions,
	gdriveDownload,
	gdriveImport,
	gdriveList,
} from "@/lib/google-drive/api";

export function GoogleDriveBrowser({
	accountId,
	vaultPath,
	disabled,
}: {
	accountId: string;
	vaultPath: string | null;
	disabled: boolean;
}) {
	const { t } = useTranslation("settings");
	const [folders, setFolders] = useState<DriveFile[]>([]);
	const [draft, setDraft] = useState("");
	const [search, setSearch] = useState("");
	const [files, setFiles] = useState<DriveFile[]>([]);
	const [token, setToken] = useState<string | null>(null);
	const [destination, setDestination] = useState("");
	const [loading, setLoading] = useState(false);
	const [transferring, setTransferring] = useState(false);
	const folder = folders.at(-1) ?? null;
	const folderId = folder?.id ?? null;
	const failure = t("googleDrive.operationFailed");
	const busy = disabled || loading || transferring;

	const load = useCallback(
		async (pageToken: string | null = null) => {
			setLoading(true);
			try {
				const page = await gdriveList(
					accountId,
					folderId,
					search || null,
					pageToken,
				);
				setFiles((current) =>
					pageToken ? [...current, ...page.files] : page.files,
				);
				setToken(page.nextPageToken);
			} catch {
				notifyError(failure);
			} finally {
				setLoading(false);
			}
		},
		[accountId, folderId, search, failure],
	);
	useEffect(() => {
		setFiles([]);
		setToken(null);
		void load();
	}, [load]);

	const transfer = async (file: DriveFile, importing: boolean) => {
		if (!vaultPath) return;
		setTransferring(true);
		try {
			if (importing) await gdriveImport(vaultPath, accountId, file.id);
			else
				await gdriveDownload(vaultPath, accountId, file.id, destination.trim());
			notifySuccess(
				t(importing ? "googleDrive.imported" : "googleDrive.downloaded", {
					name: file.name,
				}),
			);
		} catch {
			notifyError(failure);
		} finally {
			setTransferring(false);
		}
	};

	return (
		<SettingsRow label={folder?.name ?? t("googleDrive.browse")}>
			<div className="w-full min-w-0 space-y-2">
				<form
					className="flex flex-wrap gap-2"
					onSubmit={(event) => {
						event.preventDefault();
						if (busy) return;
						const next = draft.trim();
						if (next === search) void load();
						else setSearch(next);
					}}
				>
					<Input
						aria-label={t("googleDrive.search")}
						placeholder={t("googleDrive.search")}
						value={draft}
						disabled={busy}
						onChange={(event) => setDraft(event.target.value)}
						data-ui-action="googleDrive.browser.search"
					/>
					<Button
						type="submit"
						size="sm"
						variant="outline"
						disabled={busy}
						data-ui-action="googleDrive.browser.refresh"
					>
						{t("googleDrive.search")}
					</Button>
				</form>
				{vaultPath ? (
					<Input
						aria-label={t("googleDrive.destination")}
						placeholder={t("googleDrive.destination")}
						value={destination}
						disabled={busy}
						onChange={(event) => setDestination(event.target.value)}
						data-ui-action="googleDrive.browser.destination"
					/>
				) : null}
				{folder ? (
					<Button
						type="button"
						size="sm"
						variant="ghost"
						disabled={busy}
						data-ui-action="googleDrive.browser.up"
						onClick={() => {
							setFolders(folders.slice(0, -1));
							setDraft("");
							setSearch("");
						}}
					>
						{t("googleDrive.up")}
					</Button>
				) : null}
				<ul className="space-y-1">
					{files.map((file) => {
						const actions = driveFileActions(file.mimeType);
						return (
							<li
								key={file.id}
								className="flex flex-wrap items-center gap-2 text-sm"
							>
								{file.mimeType === DRIVE_FOLDER_MIME ? (
									<Button
										type="button"
										size="sm"
										variant="ghost"
										disabled={busy}
										className="min-w-0 flex-1 justify-start"
										data-ui-action="googleDrive.browser.open"
										onClick={() => {
											setFolders([...folders, file]);
											setDraft("");
											setSearch("");
										}}
									>
										<span className="truncate">{file.name}</span>
									</Button>
								) : (
									<span className="min-w-0 flex-1 truncate">{file.name}</span>
								)}
								{actions.importPdf && vaultPath ? (
									<Button
										type="button"
										size="sm"
										disabled={busy}
										data-ui-action="googleDrive.browser.import"
										onClick={() => void transfer(file, true)}
									>
										{t("googleDrive.import")}
									</Button>
								) : null}
								{actions.download && vaultPath ? (
									<Button
										type="button"
										size="sm"
										variant="outline"
										disabled={busy || !destination.trim()}
										data-ui-action="googleDrive.browser.download"
										onClick={() => void transfer(file, false)}
									>
										{t("googleDrive.download")}
									</Button>
								) : null}
							</li>
						);
					})}
				</ul>
				{token ? (
					<Button
						type="button"
						size="sm"
						variant="outline"
						disabled={busy}
						data-ui-action="googleDrive.browser.nextPage"
						onClick={() => void load(token)}
					>
						{t("googleDrive.nextPage")}
					</Button>
				) : null}
			</div>
		</SettingsRow>
	);
}
