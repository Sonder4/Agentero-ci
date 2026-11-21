import {
	FileText,
	ImageIcon,
	Plus,
	Sparkles,
	TriangleAlert,
} from "lucide-react";
import { useRef } from "react";
import { useTranslation } from "react-i18next";
import {
	DropdownMenu,
	DropdownMenuContent,
	DropdownMenuItem,
	DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { InputGroupButton } from "@/components/ui/input-group";
import { usePickComposerImages } from "./composer-attachments";

export function ComposerAddMenu({
	disabled,
	onReference,
	onDiagnostic,
}: {
	disabled: boolean;
	onReference: (trigger: "@" | "$") => void;
	onDiagnostic?: () => void;
}) {
	const { t } = useTranslation("agent");
	const { pickImages, picking } = usePickComposerImages();
	const reference = useRef<"@" | "$" | null>(null);
	return (
		<DropdownMenu>
			<DropdownMenuTrigger asChild>
				<InputGroupButton
					type="button"
					size="icon-xs"
					variant="ghost"
					aria-label={t("composer.add")}
					data-ui-action="agent.composer.add"
					disabled={disabled}
					className="size-7 shrink-0 rounded-full text-muted-foreground"
				>
					<Plus className="size-4" aria-hidden />
				</InputGroupButton>
			</DropdownMenuTrigger>
			<DropdownMenuContent
				align="start"
				side="top"
				className="min-w-44 rounded-xl"
				onCloseAutoFocus={(event) => {
					if (!reference.current) return;
					event.preventDefault();
					onReference(reference.current);
					reference.current = null;
				}}
			>
				<DropdownMenuItem
					data-ui-action="agent.composer.add.reference"
					onSelect={() => {
						reference.current = "@";
					}}
				>
					<FileText aria-hidden /> {t("composer.addReference")}
				</DropdownMenuItem>
				<DropdownMenuItem
					data-ui-action="agent.composer.add.image"
					disabled={picking}
					onSelect={() => void pickImages()}
				>
					<ImageIcon aria-hidden /> {t("composer.attachImage")}
				</DropdownMenuItem>
				<DropdownMenuItem
					data-ui-action="agent.composer.add.skill"
					onSelect={() => {
						reference.current = "$";
					}}
				>
					<Sparkles aria-hidden /> {t("composer.addSkill")}
				</DropdownMenuItem>
				{onDiagnostic ? (
					<DropdownMenuItem
						data-ui-action="agent.composer.add.diagnostic"
						onSelect={onDiagnostic}
					>
						<TriangleAlert aria-hidden /> {t("composer.addDiagnostic")}
					</DropdownMenuItem>
				) : null}
			</DropdownMenuContent>
		</DropdownMenu>
	);
}
