import { Settings2 } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import {
	SettingsGroup,
	SettingsRow,
} from "@/components/settings/settings-layout";
import { Button } from "@/components/ui/button";
import {
	Dialog,
	DialogContent,
	DialogDescription,
	DialogFooter,
	DialogHeader,
	DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import {
	Select,
	SelectContent,
	SelectItem,
	SelectTrigger,
	SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import type { ImageRoute, OnlineProvider } from "@/lib/core/bindings";
import { errorText } from "@/lib/core/error";
import { notifyError } from "@/lib/core/notify";
import {
	configureOnline,
	onlineProviders,
	useOnlineStatus,
} from "@/lib/plugins/online";

export function OnlinePluginsSettings({ vault }: { vault: string }) {
	const { t } = useTranslation("onlinePlugins");
	const [editing, setEditing] = useState<OnlineProvider | null>(null);
	const [key, setKey] = useState("");
	const [route, setRoute] = useState<ImageRoute>("magpie");
	const [busy, setBusy] = useState(false);
	const status = useOnlineStatus(vault);
	const open = (provider: OnlineProvider) => {
		setKey("");
		setRoute(status?.image.configured ? status.image.imageRoute : "magpie");
		setEditing(provider);
	};
	const save = async (
		provider: OnlineProvider,
		enabled: boolean,
		apiKey: string | null,
		imageRoute: ImageRoute | null = null,
	) => {
		setBusy(true);
		try {
			await configureOnline(vault, provider, enabled, apiKey, imageRoute);
			setEditing(null);
			setKey("");
		} catch (error) {
			notifyError(t("failed"), {
				description: t(`errors.${errorText(error)}`, {
					defaultValue: t("unknownError"),
				}),
			});
		} finally {
			setBusy(false);
		}
	};
	return (
		<>
			<SettingsGroup>
				{onlineProviders.map((provider) => (
					<SettingsRow
						key={provider}
						label={t(`provider.${provider}`)}
						description={t(`description.${provider}`)}
					>
						<div className="flex items-center gap-2">
							<Button
								variant="ghost"
								size="icon-sm"
								aria-label={t("configure", { name: t(`provider.${provider}`) })}
								data-ui-action={`settings.plugins.${provider}.configure`}
								disabled={busy}
								onClick={() => open(provider)}
							>
								<Settings2 className="size-4" aria-hidden />
							</Button>
							<Switch
								aria-label={t("enable", { name: t(`provider.${provider}`) })}
								data-ui-action={`settings.plugins.${provider}.toggle`}
								disabled={busy}
								checked={status?.[provider].enabled ?? false}
								onCheckedChange={(enabled) => {
									if (enabled && !status?.[provider].configured) open(provider);
									else void save(provider, enabled, null);
								}}
							/>
						</div>
					</SettingsRow>
				))}
			</SettingsGroup>
			{editing ? (
				<Dialog
					open
					onOpenChange={(open) => {
						if (!open && !busy) {
							setEditing(null);
							setKey("");
						}
					}}
				>
					<DialogContent>
						<DialogHeader>
							<DialogTitle>{t(`provider.${editing}`)}</DialogTitle>
							<DialogDescription>
								{t(`credential.${editing === "image" ? route : "search"}`)}
							</DialogDescription>
						</DialogHeader>
						<form
							className="space-y-4"
							onSubmit={(event) => {
								event.preventDefault();
								if (!busy)
									void save(
										editing,
										true,
										key.trim() || null,
										editing === "image" ? route : null,
									);
							}}
						>
							{editing === "image" ? (
								<Select
									value={route}
									onValueChange={(value: ImageRoute) => {
										setRoute(value);
										setKey("");
									}}
								>
									<SelectTrigger
										className="w-full"
										aria-label={t("route.label")}
										data-ui-action="settings.plugins.image.route"
									>
										<SelectValue />
									</SelectTrigger>
									<SelectContent>
										<SelectItem
											value="magpie"
											data-ui-action="settings.plugins.image.route.magpie"
										>
											{t("route.magpie")}
										</SelectItem>
										<SelectItem
											value="openAi"
											data-ui-action="settings.plugins.image.route.openAi"
										>
											{t("route.openAi")}
										</SelectItem>
									</SelectContent>
								</Select>
							) : null}
							<Input
								type="password"
								name="api-key"
								autoComplete="off"
								maxLength={512}
								aria-label={t("apiKey")}
								data-ui-action="settings.plugins.online.key"
								placeholder={
									status?.[editing].configured &&
									(editing === "search" || status.image.imageRoute === route)
										? t("keyStored")
										: t("apiKey")
								}
								value={key}
								onChange={(event) => setKey(event.target.value)}
							/>
							<DialogFooter>
								{status?.[editing].configured ? (
									<Button
										variant="ghost"
										type="button"
										data-ui-action="settings.plugins.online.disconnect"
										disabled={busy}
										onClick={() => void save(editing, false, "")}
									>
										{t("disconnect")}
									</Button>
								) : null}
								<Button
									type="submit"
									data-ui-action="settings.plugins.online.save"
									disabled={
										busy ||
										(!key.trim() &&
											!(
												status?.[editing].configured &&
												(editing === "search" ||
													status.image.imageRoute === route)
											))
									}
								>
									{t("saveAndEnable")}
								</Button>
							</DialogFooter>
						</form>
					</DialogContent>
				</Dialog>
			) : null}
		</>
	);
}
