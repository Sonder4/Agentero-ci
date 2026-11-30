import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import {
	Dialog,
	DialogContent,
	DialogDescription,
	DialogFooter,
	DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";

export function DriveDownloadDialog({
	onClose,
	onDownload,
}: {
	onClose: () => void;
	onDownload: (directory: string) => void;
}) {
	const { t } = useTranslation("sidebar");
	const [directory, setDirectory] = useState("");
	return (
		<Dialog
			open
			onOpenChange={(open) => {
				if (!open) onClose();
			}}
		>
			<DialogContent>
				<DialogTitle>{t("fileTree.driveDownload")}</DialogTitle>
				<DialogDescription>{t("fileTree.driveDownloadHint")}</DialogDescription>
				<form
					onSubmit={(event) => {
						event.preventDefault();
						onDownload(directory.trim());
					}}
					className="space-y-4"
				>
					<Input
						aria-label={t("fileTree.driveDestination")}
						placeholder={t("fileTree.driveDestination")}
						data-ui-action="vault.drive.download.destination"
						value={directory}
						onChange={(event) => setDirectory(event.target.value)}
					/>
					<DialogFooter>
						<Button type="submit" data-ui-action="vault.drive.download.confirm">
							{t("fileTree.driveDownload")}
						</Button>
					</DialogFooter>
				</form>
			</DialogContent>
		</Dialog>
	);
}
