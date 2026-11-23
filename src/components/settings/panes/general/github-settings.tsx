import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { GitHubAuthStatus } from "@/lib/core/bindings";
import { notifyError } from "@/lib/core/notify";
import { hasSecret } from "@/lib/core/secret-mask";
import { isTauri } from "@/lib/core/tauri";
import {
	githubAuthImportGh,
	githubAuthStatus,
	githubAuthTest,
	saveGitHubToken,
} from "@/lib/forge/github";
import { GitHubSettingsBlock } from "./github-settings-block";

export function GitHubSettings({ savedToken }: { savedToken: string }) {
	const { t } = useTranslation("settings");
	const [auth, setAuth] = useState<GitHubAuthStatus | null>(null);
	const [busy, setBusy] = useState(false);
	const [failed, setFailed] = useState(false);
	const generation = useRef(0);
	const showFailure = useCallback(
		(operation: string, code?: string) => {
			notifyError(t("github.failed"), {
				diagnostic: { operation, code: code ?? "forge_request_failed" },
			});
		},
		[t],
	);
	const refresh = useCallback(async () => {
		if (!isTauri()) return;
		const request = ++generation.current;
		setBusy(true);
		setAuth(null);
		setFailed(false);
		try {
			const result = await githubAuthStatus();
			if (request !== generation.current) return;
			setAuth(result);
			setFailed(Boolean(result.problem));
			if (result.problem) showFailure("github.auth.status", result.problem);
		} catch {
			if (request !== generation.current) return;
			setFailed(true);
			showFailure("github.auth.status");
		} finally {
			if (request === generation.current) setBusy(false);
		}
	}, [showFailure]);
	useEffect(() => {
		// A changed masked setting invalidates any in-flight account response.
		void savedToken;
		void refresh();
		return () => {
			generation.current += 1;
		};
	}, [savedToken, refresh]);
	const run = async (operation: string, action: () => Promise<unknown>) => {
		const request = ++generation.current;
		setBusy(true);
		setAuth(null);
		try {
			await action();
			if (request === generation.current) await refresh();
		} catch {
			if (request === generation.current) {
				setFailed(true);
				showFailure(operation);
			}
		} finally {
			if (request === generation.current) setBusy(false);
		}
	};
	if (!isTauri()) return null;
	return (
		<GitHubSettingsBlock
			configured={hasSecret(savedToken)}
			account={auth?.account ?? null}
			status={
				busy
					? "checking"
					: failed
						? "failed"
						: auth?.account
							? "connected"
							: "idle"
			}
			ghCliAuthenticated={auth?.ghCliAuthenticated ?? false}
			busy={busy}
			onSave={(token) =>
				void run("github.auth.save", () => saveGitHubToken(token))
			}
			onTest={() => void run("github.auth.test", githubAuthTest)}
			onImportGh={() => void run("github.auth.import_gh", githubAuthImportGh)}
			onDisconnect={() =>
				void run("github.auth.disconnect", () => saveGitHubToken(""))
			}
		/>
	);
}
