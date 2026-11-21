import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { type PermissionRequest, respondPermission } from "@/lib/agent";
import { notifyError } from "@/lib/core/notify";

export function ComposerPermission({
	request,
	onDismiss,
}: {
	request: PermissionRequest;
	onDismiss: () => void;
}) {
	const { t } = useTranslation("agent");
	const [pending, setPending] = useState(false);
	const allow =
		request.options.find((option) => option.kind === "allow_once") ??
		request.options.find((option) => option.kind.startsWith("allow"));
	const deny = request.options.find((option) => option.kind === "reject_once");
	const respond = async (id: string | null) => {
		setPending(true);
		try {
			await respondPermission(request.requestId, id);
			onDismiss();
		} catch (error) {
			notifyError(error instanceof Error ? error.message : String(error));
			setPending(false);
		}
	};

	return (
		<section
			aria-label={t("permission.title")}
			className="rounded-xl border border-border bg-background px-3 py-2.5"
		>
			<p role="status" className="text-sm font-medium">
				{request.title || t("permission.title")}
			</p>
			{request.host ? (
				<p className="text-muted-foreground text-xs">
					{t("permission.remoteHost", { host: request.host })}
				</p>
			) : null}
			{request.paths.length ? (
				<ul className="my-1 max-h-20 overflow-auto text-muted-foreground text-xs">
					{request.paths.map((path) => (
						<li key={path} className="wrap-anywhere">
							{path}
						</li>
					))}
				</ul>
			) : null}
			<div className="mt-2 flex flex-wrap items-center gap-1">
				{allow ? (
					<Button
						type="button"
						size="sm"
						disabled={pending}
						data-ui-action="agent.permission.allow"
						onClick={() => void respond(allow.optionId)}
					>
						{allow.name ||
							(allow.kind === "allow_always"
								? t("permission.kind.allowAlways")
								: t("permission.kind.allowOnce"))}
					</Button>
				) : null}
				<Button
					type="button"
					size="sm"
					variant="ghost"
					disabled={pending}
					data-ui-action="agent.permission.deny"
					onClick={() => void respond(deny?.optionId ?? null)}
				>
					{deny?.name || t("permission.deny")}
				</Button>
				{request.options
					.filter((option) => option !== allow && option !== deny)
					.map((option) => (
						<Button
							key={option.optionId}
							type="button"
							size="sm"
							variant="ghost"
							disabled={pending}
							data-ui-action={`agent.permission.option.${option.optionId}`}
							onClick={() => void respond(option.optionId)}
						>
							{option.name ||
								(option.kind === "allow_always"
									? t("permission.kind.allowAlways")
									: option.kind === "reject_always"
										? t("permission.kind.rejectAlways")
										: option.optionId)}
						</Button>
					))}
			</div>
		</section>
	);
}
