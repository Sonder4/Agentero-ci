import { useTranslation } from "react-i18next";
import { cn } from "@/lib/core/utils";
import {
	type TabletVaultSource,
	tabletVaultSource,
} from "@/lib/vault/android-storage";

const LABEL_KEYS = {
	shared: "vault.storage.sourceShared",
	imported: "vault.storage.sourceImported",
	private: "vault.storage.sourcePrivate",
} as const satisfies Record<TabletVaultSource, string>;

/** Where a tablet local Vault lives: shared, imported through SAF, or App-only. */
export function TabletVaultSourceBadge({
	path,
	className,
}: {
	path: string;
	className?: string;
}) {
	const { t } = useTranslation("app");
	const source = tabletVaultSource(path);
	return (
		<span
			data-vault-source={source}
			className={cn(
				"shrink-0 rounded bg-muted px-1 py-0.5 text-caption text-muted-foreground",
				className,
			)}
		>
			{t(LABEL_KEYS[source])}
		</span>
	);
}
