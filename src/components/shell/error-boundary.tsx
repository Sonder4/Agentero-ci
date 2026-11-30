import { Component, type ErrorInfo, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import i18n from "@/i18n";
import { logger } from "@/lib/core/logger";

type Props = {
	children: ReactNode;
	label?: string;
	/**
	 * Errors the subtree recovers from by remounting (what "Try again" does).
	 * They are retried once automatically instead of showing the error card;
	 * a second failure within AUTO_RECOVER_WINDOW_MS shows the card as usual.
	 */
	autoRecover?: (error: Error) => boolean;
};

type State = {
	error: Error | null;
};

/** One automatic retry per window, so a persistent failure cannot loop. */
export const AUTO_RECOVER_WINDOW_MS = 5000;

/** Catches render crashes so the window does not go fully blank. */
export class ErrorBoundary extends Component<Props, State> {
	state: State = { error: null };
	private lastAutoRecoverAt = Number.NEGATIVE_INFINITY;
	private recoverTimer: ReturnType<typeof setTimeout> | null = null;

	static getDerivedStateFromError(error: Error): State {
		return { error };
	}

	componentDidCatch(error: Error, info: ErrorInfo) {
		const label = this.props.label ? `:${this.props.label}` : "";
		logger.error(
			`ErrorBoundary${label} ${error.message} componentStack=${(info.componentStack ?? "").trim().slice(0, 400)}`,
		);
		console.error(`[ErrorBoundary${label}]`, error, info);
		const now = Date.now();
		if (
			this.props.autoRecover?.(error) &&
			now - this.lastAutoRecoverAt > AUTO_RECOVER_WINDOW_MS
		) {
			this.lastAutoRecoverAt = now;
			this.recoverTimer = setTimeout(() => {
				this.recoverTimer = null;
				this.setState({ error: null });
			}, 0);
		}
	}

	componentWillUnmount() {
		if (this.recoverTimer !== null) clearTimeout(this.recoverTimer);
	}

	render() {
		const { error } = this.state;
		if (!error) return this.props.children;

		return (
			<div className="flex h-full min-h-0 flex-col items-center justify-center gap-3 bg-background p-6 text-center text-foreground">
				<p className="font-medium text-sm">{i18n.t("common:somethingWrong")}</p>
				<p className="max-w-md break-words text-destructive text-xs">
					{error.message}
				</p>
				<Button
					type="button"
					size="sm"
					variant="outline"
					onClick={() => this.setState({ error: null })}
				>
					{i18n.t("common:tryAgain")}
				</Button>
			</div>
		);
	}
}
