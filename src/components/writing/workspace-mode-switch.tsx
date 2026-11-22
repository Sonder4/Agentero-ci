/**
 * Research / Writing switch in the window navigation. Each mode keeps its
 * own tabs; the switch swaps the whole workspace.
 */

import { BookOpen, ScrollText } from "lucide-react";
import { type KeyboardEvent, useRef } from "react";
import { useTranslation } from "react-i18next";
import { cn } from "@/lib/core/utils";
import type { WorkspaceMode } from "@/lib/workspace/mode";

const MODES: {
	value: WorkspaceMode;
	icon: typeof BookOpen;
	labelKey: "writing.read" | "writing.write";
	hintKey: "writing.readHint" | "writing.writeHint";
}[] = [
	{
		value: "research",
		icon: BookOpen,
		labelKey: "writing.read",
		hintKey: "writing.readHint",
	},
	{
		value: "writing",
		icon: ScrollText,
		labelKey: "writing.write",
		hintKey: "writing.writeHint",
	},
];

export function WorkspaceModeSwitch({
	value,
	onChange,
	compact = false,
}: {
	value: WorkspaceMode;
	onChange: (next: WorkspaceMode) => void;
	compact?: boolean;
}) {
	const { t } = useTranslation("sidebar");
	const tabs = useRef<Partial<Record<WorkspaceMode, HTMLButtonElement>>>({});

	const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
		if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
		event.preventDefault();
		const next: WorkspaceMode =
			event.key === "ArrowRight" ? "writing" : "research";
		onChange(next);
		tabs.current[next]?.focus();
	};

	return (
		<div
			role="tablist"
			aria-orientation="horizontal"
			aria-label={t("writing.switch")}
			className="grid grid-cols-2 rounded-md bg-muted p-0.5"
			onKeyDown={onKeyDown}
		>
			{MODES.map(({ value: mode, icon: Icon, labelKey, hintKey }) => {
				const selected = value === mode;
				return (
					<button
						key={mode}
						ref={(node) => {
							tabs.current[mode] = node ?? undefined;
						}}
						type="button"
						role="tab"
						aria-selected={selected}
						data-ui-action={`workspace.mode.${mode}`}
						title={t(hintKey)}
						tabIndex={selected ? 0 : -1}
						onClick={() => onChange(mode)}
						className={cn(
							"flex h-7 min-w-0 items-center justify-center gap-1.5 rounded-[5px] px-2 font-medium text-xs outline-none transition-colors focus-visible:ring-2 focus-visible:ring-ring/50",
							selected
								? "bg-background text-foreground"
								: "text-muted-foreground hover:text-foreground",
						)}
					>
						<Icon className="size-3.5 shrink-0" aria-hidden />
						<span className={compact ? "sr-only" : "truncate"}>
							{t(labelKey)}
						</span>
					</button>
				);
			})}
		</div>
	);
}
