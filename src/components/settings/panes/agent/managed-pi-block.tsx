import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import {
	SettingsGroup,
	SettingsRow,
	SettingsSectionLabel,
} from "@/components/settings/settings-layout";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
	Select,
	SelectContent,
	SelectItem,
	SelectTrigger,
	SelectValue,
} from "@/components/ui/select";
import { commands, type PiSettings } from "@/lib/core/bindings";
import { errorText } from "@/lib/core/error";
import { callApi, callApiResult } from "@/lib/core/ipc";
import { notifyError, notifySuccess } from "@/lib/core/notify";
import { isTauri } from "@/lib/core/tauri";

type Draft = {
	enabled: boolean;
	name: string;
	api: "openai-completions" | "anthropic-messages";
	baseUrl: string;
	models: string;
	defaultModel: string;
	hasKey: boolean;
};

function toDraft(data: PiSettings): Draft {
	return {
		enabled: data.enabled ?? true,
		name: data.name ?? "",
		api: data.api ?? "openai-completions",
		baseUrl: data.baseUrl ?? "",
		models: data.models?.join("\n") ?? "",
		defaultModel: data.defaultModel ?? "",
		hasKey: data.hasKey ?? false,
	};
}

export function ManagedPiBlock() {
	const { t } = useTranslation("settings");
	const [draft, setDraft] = useState<Draft | null>(null);
	const [key, setKey] = useState<string | null>(null);
	const [saving, setSaving] = useState(false);

	useEffect(() => {
		if (!isTauri()) return;
		let mounted = true;
		void callApi(commands.agentManagedPiGet)
			.then((data) => {
				if (mounted) setDraft(toDraft(data));
			})
			.catch((error: unknown) => {
				if (mounted) notifyError(errorText(error));
			});
		return () => {
			mounted = false;
		};
	}, []);

	if (!draft) return null;
	const field = <K extends keyof Draft>(name: K, value: Draft[K]) =>
		setDraft({ ...draft, [name]: value });
	const save = async () => {
		setSaving(true);
		try {
			const data = await callApiResult(() =>
				commands.agentManagedPiSave({
					...draft,
					models: draft.models.split(/[,\n]/),
					apiKey: key,
				}),
			);
			setDraft(toDraft(data));
			setKey(null);
			notifySuccess(t("managedPi.saved"));
		} catch (error) {
			notifyError(errorText(error));
		} finally {
			setSaving(false);
		}
	};
	const actions = "settings.agent.pi";

	return (
		<>
			<SettingsSectionLabel className="mt-4">
				{t("managedPi.title")}
			</SettingsSectionLabel>
			<SettingsGroup>
				<SettingsRow
					label={t("managedPi.enabled")}
					htmlFor="managed-pi-enabled"
				>
					<input
						id="managed-pi-enabled"
						type="checkbox"
						data-ui-action={`${actions}.enabled`}
						checked={draft.enabled}
						onChange={(event) => field("enabled", event.target.checked)}
						disabled={saving}
					/>
				</SettingsRow>
				<SettingsRow label={t("managedPi.name")} htmlFor="managed-pi-name">
					<Input
						id="managed-pi-name"
						data-ui-action={`${actions}.name`}
						value={draft.name}
						onChange={(event) => field("name", event.target.value)}
						disabled={saving}
					/>
				</SettingsRow>
				<SettingsRow label={t("managedPi.api")} htmlFor="managed-pi-api">
					<Select
						value={draft.api}
						onValueChange={(value) => {
							if (
								value === "openai-completions" ||
								value === "anthropic-messages"
							)
								field("api", value);
						}}
						disabled={saving}
					>
						<SelectTrigger
							id="managed-pi-api"
							data-ui-action={`${actions}.api`}
						>
							<SelectValue />
						</SelectTrigger>
						<SelectContent>
							<SelectItem
								value="openai-completions"
								data-ui-action={`${actions}.api.openai`}
							>
								{t("managedPi.openai")}
							</SelectItem>
							<SelectItem
								value="anthropic-messages"
								data-ui-action={`${actions}.api.anthropic`}
							>
								{t("managedPi.anthropic")}
							</SelectItem>
						</SelectContent>
					</Select>
				</SettingsRow>
				<SettingsRow label={t("managedPi.url")} htmlFor="managed-pi-url">
					<Input
						id="managed-pi-url"
						data-ui-action={`${actions}.url`}
						value={draft.baseUrl}
						onChange={(event) => field("baseUrl", event.target.value)}
						disabled={saving}
					/>
				</SettingsRow>
				<SettingsRow label={t("managedPi.key")} htmlFor="managed-pi-key">
					<div className="flex min-w-0 items-center gap-2">
						<Input
							id="managed-pi-key"
							type="password"
							autoComplete="new-password"
							data-ui-action={`${actions}.key`}
							value={key ?? ""}
							placeholder={
								key === null && draft.hasKey ? "••••••••" : undefined
							}
							onChange={(event) => setKey(event.target.value)}
							disabled={saving}
						/>
						<Button
							variant="ghost"
							size="sm"
							data-ui-action={`${actions}.key.clear`}
							onClick={() => setKey("")}
							disabled={saving || !draft.hasKey || key === ""}
						>
							{t("managedPi.clearKey")}
						</Button>
					</div>
				</SettingsRow>
				<SettingsRow label={t("managedPi.models")} htmlFor="managed-pi-models">
					<textarea
						id="managed-pi-models"
						data-ui-action={`${actions}.models`}
						className="min-h-16 w-full rounded-md border bg-background p-2 text-sm"
						value={draft.models}
						onChange={(event) => field("models", event.target.value)}
						disabled={saving}
					/>
				</SettingsRow>
				<SettingsRow
					label={t("managedPi.defaultModel")}
					htmlFor="managed-pi-default"
				>
					<Input
						id="managed-pi-default"
						data-ui-action={`${actions}.default-model`}
						value={draft.defaultModel}
						onChange={(event) => field("defaultModel", event.target.value)}
						disabled={saving}
					/>
				</SettingsRow>
				<SettingsRow label={t("managedPi.apply")}>
					<Button
						data-ui-action={`${actions}.save`}
						disabled={saving}
						onClick={save}
					>
						{t(saving ? "managedPi.saving" : "managedPi.save")}
					</Button>
				</SettingsRow>
			</SettingsGroup>
		</>
	);
}
