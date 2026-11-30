import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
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
import { Label } from "@/components/ui/label";
import { notifyError } from "@/lib/core/notify";
import type { PluginArgumentSchema } from "@/lib/plugins/api";
import {
	formatArgument,
	initialPluginArguments,
	parsePluginArguments,
	pluginArgumentStore,
	settlePluginArguments,
} from "@/lib/plugins/command-arguments";

function ArgumentForm({
	title,
	schema,
}: {
	title: string;
	schema: PluginArgumentSchema;
}) {
	const { t } = useTranslation(["app", "common"]);
	const [values, setValues] = useState(() => initialPluginArguments(schema));
	const submit = () => {
		try {
			settlePluginArguments(parsePluginArguments(schema, values));
		} catch (error) {
			notifyError(
				t("plugins.invalidArgument", {
					name: error instanceof Error ? error.message : "",
				}),
			);
		}
	};
	return (
		<DialogContent className="max-h-[85vh] overflow-y-auto sm:max-w-lg">
			<DialogHeader>
				<DialogTitle>{title}</DialogTitle>
				<DialogDescription>
					{t("plugins.argumentsDescription")}
				</DialogDescription>
			</DialogHeader>
			<form
				onSubmit={(event) => {
					event.preventDefault();
					submit();
				}}
				className="flex flex-col gap-3"
			>
				{Object.entries(schema.properties ?? {}).map(([name, property]) => {
					const id = `plugin-argument-${name}`;
					const options =
						property.enum ??
						(property.type === "boolean" ? [true, false] : null);
					return (
						<div className="flex flex-col gap-1.5" key={name}>
							<Label htmlFor={id}>
								{property.title || name}
								{schema.required?.includes(name) ? " *" : ""}
							</Label>
							{options ? (
								<select
									id={id}
									value={values[name] ?? ""}
									data-ui-action={`plugin.arguments.${name}`}
									className="h-8 w-full rounded-lg border border-input bg-transparent px-2 text-sm"
									onChange={(event) => {
										const value = event.target.value;
										setValues((current) => {
											const next = { ...current };
											if (value === "") delete next[name];
											else next[name] = value;
											return next;
										});
									}}
								>
									<option value="">{t("plugins.selectArgument")}</option>
									{options.map((option) => (
										<option
											key={JSON.stringify(option)}
											value={formatArgument(option, {
												...property,
												enum: options,
											})}
										>
											{typeof option === "string"
												? option
												: JSON.stringify(option)}
										</option>
									))}
								</select>
							) : (
								<Input
									id={id}
									value={values[name] ?? ""}
									data-ui-action={`plugin.arguments.${name}`}
									onChange={(event) =>
										setValues((current) => ({
											...current,
											[name]: event.target.value,
										}))
									}
								/>
							)}
							{property.description && (
								<p className="text-xs text-muted-foreground">
									{property.description}
								</p>
							)}
						</div>
					);
				})}
				<DialogFooter>
					<Button
						type="button"
						variant="outline"
						data-ui-action="plugin.arguments.cancel"
						onClick={() => settlePluginArguments(null)}
					>
						{t("cancel", { ns: "common" })}
					</Button>
					<Button type="submit" data-ui-action="plugin.arguments.run">
						{t("plugins.runCommand")}
					</Button>
				</DialogFooter>
			</form>
		</DialogContent>
	);
}

export function PluginArgumentsDialog() {
	const request = useStore(pluginArgumentStore, (state) => state.request);
	return (
		<Dialog
			open={Boolean(request)}
			onOpenChange={(open) => {
				if (!open) settlePluginArguments(null);
			}}
		>
			{request && (
				<ArgumentForm
					key={request.id}
					title={request.title}
					schema={request.schema}
				/>
			)}
		</Dialog>
	);
}
