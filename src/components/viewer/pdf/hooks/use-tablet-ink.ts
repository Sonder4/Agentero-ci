import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import i18n from "@/i18n";
import { isBridgeVaultPath } from "@/lib/bridge/vault-scope";
import { errorText } from "@/lib/core/error";
import { notifyError } from "@/lib/core/notify";
import { joinPath } from "@/lib/core/path";
import { isTabletWorkspace } from "@/lib/core/tauri";
import { toSafeDisposer } from "@/lib/core/tauri-events";
import { listen } from "@/lib/core/workspace-transport";
import {
	changePaperInk,
	INK_FILE,
	type InkEntry,
	type InkStroke,
	paperInkPath,
	readPaperInk,
} from "@/lib/pdf/tablet-ink";
import { listenVaultFileChangedGated } from "@/lib/vault/file-change-gate";

export function useTabletInk(paper: string | null, enabled: boolean) {
	const path = enabled && isTabletWorkspace() ? paper : null;
	const [eraser, setEraser] = useState(false);
	const [snapshot, setSnapshot] = useState<{
		path: string;
		entries: InkEntry[];
	} | null>(null);
	const reloadRef = useRef<(() => void) | null>(null);

	useEffect(() => {
		if (!path) return;
		let active = true;
		let latest = 0;
		const reload = () => {
			const sequence = ++latest;
			void readPaperInk(path)
				.then((entries) => {
					if (active && sequence === latest) setSnapshot({ path, entries });
				})
				.catch((error) => {
					if (active && sequence === latest) notifyError(errorText(error));
				});
		};
		reloadRef.current = reload;
		reload();
		const offFiles = listenVaultFileChangedGated(({ paths }) => {
			if (
				paths.includes(paperInkPath(path)) ||
				paths.includes(joinPath(path, INK_FILE))
			)
				reload();
		});
		const offMarks = isBridgeVaultPath(path)
			? toSafeDisposer(
					listen<{ paperPath: string; kind: string }>(
						"paper:marks-changed",
						({ payload }) => {
							if (payload.paperPath === path && payload.kind === "ink")
								reload();
						},
					),
				)
			: undefined;
		window.addEventListener("focus", reload);
		return () => {
			active = false;
			reloadRef.current = null;
			offFiles();
			offMarks?.();
			window.removeEventListener("focus", reload);
		};
	}, [path]);

	const change = useCallback(
		async (stroke: InkStroke, erase?: InkEntry) => {
			if (!path) return;
			try {
				const { conflict } = await changePaperInk(
					path,
					stroke,
					!!erase,
					erase?.version ?? null,
				);
				if (conflict)
					notifyError(i18n.t("viewer:pdf.annotationRemoteConflict"));
			} catch (error) {
				notifyError(errorText(error));
			} finally {
				reloadRef.current?.();
			}
		},
		[path],
	);

	return useMemo(
		() => ({
			path,
			eraser,
			setEraser,
			entries: snapshot && snapshot.path === path ? snapshot.entries : null,
			change,
		}),
		[path, eraser, snapshot, change],
	);
}
