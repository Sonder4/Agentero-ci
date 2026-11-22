/** Writing mode with no open project: point at the project list or create one. */

import { Plus } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import {
	Popover,
	PopoverContent,
	PopoverTrigger,
} from "@/components/ui/popover";
import { joinVaultPath } from "@/lib/vault";
import { NewProjectForm } from "./new-project-form";

export function WritingEmptyState({ vaultPath }: { vaultPath: string }) {
	const { t } = useTranslation("sidebar");
	const [open, setOpen] = useState(false);
	return (
		<div className="pointer-events-none absolute inset-0 z-10 flex items-center justify-center">
			<div className="pointer-events-auto flex flex-col items-center gap-3 text-sm">
				<p className="text-muted-foreground">{t("writing.emptyTitle")}</p>
				<Popover open={open} onOpenChange={setOpen}>
					<PopoverTrigger asChild>
						<Button
							type="button"
							variant="ghost"
							size="sm"
							data-ui-action="writing.project.new"
						>
							<Plus aria-hidden />
							{t("writing.newProject")}
						</Button>
					</PopoverTrigger>
					<PopoverContent align="center" className="w-72">
						<NewProjectForm
							vaultPath={vaultPath}
							parent={joinVaultPath(vaultPath, "thesis")}
							startOpen
							onCreated={() => setOpen(false)}
						/>
					</PopoverContent>
				</Popover>
			</div>
		</div>
	);
}
