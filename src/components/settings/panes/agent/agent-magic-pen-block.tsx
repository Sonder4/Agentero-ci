/**
 * Settings for the writing magic pen's quick notes: rename, rewrite, pick an
 * icon, add (up to eight), remove, or restore the presets, with the wheel
 * shown beside the list. Only changes from the presets are saved. After
 * Papilot's quick-note settings (MIT, Copyright 2026 Cui Chen).
 */

import { Plus, RotateCcw, Trash2 } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import {
	SettingsGroup,
	SettingsSectionLabel,
} from "@/components/settings/settings-layout";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
	Popover,
	PopoverContent,
	PopoverTrigger,
} from "@/components/ui/popover";
import { QuietIconButton } from "@/components/ui/quiet-icon-button";
import { Textarea } from "@/components/ui/textarea";
import {
	MAGIC_NOTE_ICON,
	MagicRingPreview,
	useMagicNotes,
} from "@/components/writing/magic-pen-wheel";
import { cn } from "@/lib/core/utils";
import {
	MAGIC_NOTE_ICONS,
	MAGIC_NOTE_LIMIT,
	type MagicNote,
	type MagicNoteIcon,
	presetMagicNotes,
	saveMagicNotes,
} from "@/lib/writing/magic-pen";

export function AgentMagicPenBlock() {
	const { t } = useTranslation("settings");
	const { t: tSidebar } = useTranslation("sidebar");
	const saved = useMagicNotes();
	// Rows edit locally so a name or instruction can be empty while typing;
	// only complete notes are saved.
	const [notes, setNotes] = useState<MagicNote[]>(saved);
	const [editing, setEditing] = useState<number | null>(null);
	const presets = () => presetMagicNotes((key) => tSidebar(key as never));

	const commit = (next: MagicNote[]) => {
		setNotes(next);
		saveMagicNotes(
			next.filter((note) => note.label.trim() && note.instruction.trim()),
			presets(),
		);
	};
	const change = (index: number, patch: Partial<MagicNote>) =>
		commit(
			notes.map((note, at) => (at === index ? { ...note, ...patch } : note)),
		);
	const add = () => {
		if (notes.length >= MAGIC_NOTE_LIMIT) return;
		setEditing(notes.length);
		setNotes([
			...notes,
			{
				id: `custom-${Date.now().toString(36)}`,
				label: "",
				instruction: "",
				icon: "comments",
			},
		]);
	};
	const remove = (index: number) => {
		setEditing(null);
		commit(notes.filter((_, at) => at !== index));
	};
	const reset = () => {
		setEditing(null);
		commit(presets());
	};
	const shown = notes.filter(
		(note) => note.label.trim() && note.instruction.trim(),
	);
	const highlight =
		editing === null ? null : shown.indexOf(notes[editing] as MagicNote);

	return (
		<>
			<SettingsSectionLabel className="mt-4">
				{t("agent.magicPen.section")}
			</SettingsSectionLabel>
			<p className="mb-3 px-0.5 text-muted-foreground text-xs leading-relaxed">
				{t("agent.magicPen.hint")}
			</p>
			<SettingsGroup>
				{/* Wheel preview sits above the list so the list keeps the full row
				    width (side by side it squeezed the textareas to ~250px). */}
				<div className="flex flex-col gap-3 px-3.5 py-3">
					<div className="flex justify-center">
						<MagicRingPreview
							notes={shown}
							highlight={
								highlight !== null && highlight >= 0 ? highlight : null
							}
						/>
					</div>
					<ol className="flex w-full min-w-0 flex-col gap-2">
						{notes.map((note, index) => (
							<MagicNoteRow
								key={note.id}
								note={note}
								onFocus={() => setEditing(index)}
								onChange={(patch) => change(index, patch)}
								onRemove={() => remove(index)}
							/>
						))}
					</ol>
				</div>
				<div className="flex items-center gap-2 border-border border-t px-3.5 py-2">
					<Button
						type="button"
						variant="ghost"
						size="sm"
						data-ui-action="settings.quickNotes.add"
						disabled={notes.length >= MAGIC_NOTE_LIMIT}
						title={
							notes.length >= MAGIC_NOTE_LIMIT
								? t("agent.magicPen.limit", { count: MAGIC_NOTE_LIMIT })
								: undefined
						}
						onClick={add}
					>
						<Plus className="size-3.5" aria-hidden />
						{t("agent.magicPen.add")}
					</Button>
					<Button
						type="button"
						variant="ghost"
						size="sm"
						className="ml-auto text-muted-foreground"
						data-ui-action="settings.quickNotes.reset"
						onClick={reset}
					>
						<RotateCcw className="size-3.5" aria-hidden />
						{t("agent.magicPen.reset")}
					</Button>
				</div>
			</SettingsGroup>
		</>
	);
}

function MagicNoteRow({
	note,
	onFocus,
	onChange,
	onRemove,
}: {
	note: MagicNote;
	onFocus: () => void;
	onChange: (patch: Partial<MagicNote>) => void;
	onRemove: () => void;
}) {
	const { t } = useTranslation("settings");
	const [picking, setPicking] = useState(false);
	const Icon = MAGIC_NOTE_ICON[note.icon];
	return (
		<li className="flex items-start gap-1.5" onFocus={onFocus}>
			<Popover open={picking} onOpenChange={setPicking}>
				<PopoverTrigger asChild>
					<QuietIconButton
						className="size-7 shrink-0"
						aria-label={t("agent.magicPen.icon")}
						title={t("agent.magicPen.icon")}
						data-ui-action={`settings.quickNotes.iconPicker.${note.id}`}
					>
						<Icon className="size-4" aria-hidden />
					</QuietIconButton>
				</PopoverTrigger>
				<PopoverContent align="start" className="w-auto p-1.5">
					<div
						role="listbox"
						aria-label={t("agent.magicPen.icon")}
						className="grid grid-cols-5 gap-0.5"
					>
						{MAGIC_NOTE_ICONS.map((id) => (
							<IconChoice
								key={id}
								icon={id}
								noteId={note.id}
								selected={note.icon === id}
								onPick={() => {
									onChange({ icon: id });
									setPicking(false);
								}}
							/>
						))}
					</div>
				</PopoverContent>
			</Popover>
			<div className="flex min-w-0 flex-1 flex-col gap-1">
				<Input
					value={note.label}
					maxLength={24}
					aria-label={t("agent.magicPen.name")}
					placeholder={t("agent.magicPen.name")}
					data-ui-action={`settings.quickNotes.name.${note.id}`}
					className="h-7 text-xs"
					onChange={(event) => onChange({ label: event.target.value })}
				/>
				<Textarea
					value={note.instruction}
					rows={1}
					maxLength={1000}
					aria-label={t("agent.magicPen.instruction")}
					placeholder={t("agent.magicPen.instruction")}
					data-ui-action={`settings.quickNotes.instruction.${note.id}`}
					// Grows with its content (field-sizing-content from the base
					// Textarea); no drag handle.
					className="min-h-0 resize-none text-xs"
					onChange={(event) => onChange({ instruction: event.target.value })}
				/>
			</div>
			<QuietIconButton
				tone="destructive"
				// Same h-7 as the name input with no top offset: centers line up.
				className="size-7 shrink-0"
				aria-label={t("agent.magicPen.remove")}
				title={t("agent.magicPen.remove")}
				data-ui-action={`settings.quickNotes.remove.${note.id}`}
				onClick={onRemove}
			>
				<Trash2 className="size-3.5" aria-hidden />
			</QuietIconButton>
		</li>
	);
}

function IconChoice({
	icon,
	noteId,
	selected,
	onPick,
}: {
	icon: MagicNoteIcon;
	noteId: string;
	selected: boolean;
	onPick: () => void;
}) {
	const { t } = useTranslation("settings");
	const Icon = MAGIC_NOTE_ICON[icon];
	return (
		<button
			type="button"
			role="option"
			aria-selected={selected}
			aria-label={t(`agent.magicPen.icons.${icon}`)}
			title={t(`agent.magicPen.icons.${icon}`)}
			data-ui-action={`settings.quickNotes.icon.${noteId}.${icon}`}
			className={cn(
				"flex size-8 items-center justify-center rounded-md text-muted-foreground outline-none hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50",
				selected && "bg-accent text-foreground",
			)}
			onClick={onPick}
		>
			<Icon className="size-4" aria-hidden />
		</button>
	);
}
