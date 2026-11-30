import { exists, lstat } from "@tauri-apps/plugin-fs";
import i18n from "@/i18n";
import { isBridgeVaultPath } from "@/lib/bridge/vault-scope";
import { normalizeLocalPath } from "@/lib/core/path";
import { fail } from "@/lib/shell/commands/desktop-ui-target";
import { writeVaultBytes } from "@/lib/vault/fs";
import { joinVaultPath } from "@/lib/vault/path";
import { isRemoteVaultHandle } from "@/lib/vault/remote/remote-vault";

export type PdfTranslationExport = (
	bilingual?: boolean,
	out?: string,
) => Promise<number | undefined>;

// Windows resolves these names specially even when followed by an extension.
const DEVICE_NAME =
	/^(?:con|conin\$|conout\$|prn|aux|nul|com[0-9¹²³]|lpt[0-9¹²³])(?:\.|$)/i;

export async function writeScriptedPdfExport(
	vaultRoot: string | null | undefined,
	out: string,
	bytes: Uint8Array,
	stillCurrent: () => boolean,
): Promise<void> {
	if (
		!vaultRoot ||
		isBridgeVaultPath(vaultRoot) ||
		isRemoteVaultHandle(vaultRoot)
	)
		fail(
			"pdf_export_unavailable",
			i18n.t("viewer:pdf.layoutTranslate.exportLocalVault"),
		);
	const segments = out.split(/[\\/]/);
	const file = segments.at(-1);
	if (
		!file ||
		!/\.pdf$/i.test(file) ||
		segments.some(
			(part) =>
				!part ||
				part.startsWith(".") ||
				part !== part.trim() ||
				part.toLowerCase() === "agents.md" ||
				part.endsWith(".") ||
				/[<>:"|?*]/.test(part) ||
				Array.from(part).some((char) => char.charCodeAt(0) < 32) ||
				DEVICE_NAME.test(part),
		)
	)
		fail(
			"invalid_argument",
			i18n.t("viewer:pdf.layoutTranslate.exportRelativePath"),
		);
	let current = vaultRoot;
	for (const folder of segments.slice(0, -1)) {
		current = joinVaultPath(current, folder);
		const info = await lstat(normalizeLocalPath(current)).catch(() => null);
		if (!info?.isDirectory || info.isSymlink)
			fail(
				"invalid_argument",
				i18n.t("viewer:pdf.layoutTranslate.exportRelativePath"),
			);
	}
	const path = normalizeLocalPath(joinVaultPath(current, file));
	if (await exists(path).catch(() => false))
		fail(
			"pdf_export_output_exists",
			i18n.t("viewer:pdf.layoutTranslate.exportOutputExists"),
		);
	if (!stillCurrent())
		fail(
			"pdf_export_unavailable",
			i18n.t("viewer:pdf.layoutTranslate.exportUnavailable"),
		);
	try {
		await writeVaultBytes(path, bytes, { createNew: true });
	} catch {
		fail(
			"pdf_export_failed",
			i18n.t("viewer:pdf.layoutTranslate.exportWriteFailed"),
		);
	}
}
