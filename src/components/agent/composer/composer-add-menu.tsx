import {
	FileText,
	ImageIcon,
	Plus,
	Search,
	Sparkles,
	TriangleAlert,
} from "lucide-react";
import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { OnlinePluginDialog } from "@/components/agent/composer/online-plugin-dialog";
import {
	DropdownMenu,
	DropdownMenuContent,
	DropdownMenuItem,
	DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { InputGroupButton } from "@/components/ui/input-group";
import { useVaultStore } from "@/hooks/use-app-stores";
import type { OnlineMode } from "@/lib/core/bindings";
import { isMobileApp, isTauri } from "@/lib/core/tauri";
import { useOnlineStatus } from "@/lib/plugins/online";
import { isRemoteVaultHandle } from "@/lib/vault/remote/remote-vault";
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
	const { t: onlineLabel } = useTranslation("onlinePlugins");
	const vault = useVaultStore((state) => state.vaultPath);
	const localVault =
		vault && isTauri() && !isMobileApp() && !isRemoteVaultHandle(vault)
			? vault
			: null;
	const online = useOnlineStatus(localVault);
	const [selected, setSelected] = useState<{
		mode: OnlineMode;
		vault: string;
	} | null>(null);
	const onlineMode = useRef<OnlineMode | null>(null);
	const { pickImages, picking } = usePickComposerImages();
	const reference = useRef<"@" | "$" | null>(null);
	return (
		<>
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
						if (onlineMode.current && localVault) {
							event.preventDefault();
							setSelected({ mode: onlineMode.current, vault: localVault });
							onlineMode.current = null;
							return;
						}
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
					{online?.image.enabled ? (
						<DropdownMenuItem
							data-ui-action="agent.composer.add.generateImage"
							onSelect={() => {
								onlineMode.current = "image";
							}}
						>
							<ImageIcon aria-hidden />
							{onlineLabel("mode.image")}
						</DropdownMenuItem>
					) : null}
					{online?.search.enabled
						? (["search", "fetch", "research", "deepResearch"] as const).map(
								(mode) => (
									<DropdownMenuItem
										key={mode}
										data-ui-action={`agent.composer.add.deepseek.${mode}`}
										onSelect={() => {
											onlineMode.current = mode;
										}}
									>
										<Search aria-hidden />
										{onlineLabel(`mode.${mode}`)}
									</DropdownMenuItem>
								),
							)
						: null}
				</DropdownMenuContent>
			</DropdownMenu>
			{selected &&
			selected.vault === localVault &&
			online &&
			(selected.mode === "image"
				? online.image.enabled
				: online.search.enabled) ? (
				<OnlinePluginDialog
					mode={selected.mode}
					vault={selected.vault}
					imageRoute={online.image.imageRoute}
					onClose={() => setSelected(null)}
				/>
			) : null}
		</>
	);
}
