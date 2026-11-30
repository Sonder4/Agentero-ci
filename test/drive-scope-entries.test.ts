// @vitest-environment happy-dom
// Google Drive start entries: My Drive / Shared with me / Shared drives, in the
// desktop Vault tree and in the bridge panel the phone and tablet share.
// Switching an entry asks for that entry's list and leaves any open folder;
// an open folder and "Load more" keep the entry the list came from.
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const h = vi.hoisted(() => ({
	bridgeRpc: vi.fn(),
	gdriveList: vi.fn(),
	gdriveAccounts: vi.fn(),
	t: (key: string) => key,
	notifyError: vi.fn(),
}));

vi.mock("react-i18next", async (importOriginal) => ({
	...(await importOriginal<typeof import("react-i18next")>()),
	useTranslation: () => ({ t: h.t }),
}));
vi.mock("@/lib/bridge/client", async (importOriginal) => ({
	...(await importOriginal<typeof import("@/lib/bridge/client")>()),
	bridgeRpc: h.bridgeRpc,
}));
vi.mock("@/lib/google-drive/api", async (importOriginal) => ({
	...(await importOriginal<typeof import("@/lib/google-drive/api")>()),
	gdriveList: h.gdriveList,
	gdriveAccounts: h.gdriveAccounts,
}));
vi.mock("@/lib/core/notify", async (importOriginal) => ({
	...(await importOriginal<typeof import("@/lib/core/notify")>()),
	notifyError: h.notifyError,
}));

import { DriveFiles } from "@/components/mobile/mobile-drive";
import { useDriveTree } from "@/hooks/use-drive-tree";
import type { DriveAccount } from "@/lib/core/bindings";
import { DRIVE_SCOPES } from "@/lib/google-drive/scope";

(
	globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }
).IS_REACT_ACT_ENVIRONMENT = true;

const FOLDER = {
	id: "drive-1",
	name: "Lab",
	mimeType: "application/vnd.google-apps.folder",
};
const page = (token: string | null = null) => ({
	files: [FOLDER],
	nextPageToken: token,
});
const account = { id: "acc-1", label: "a@example.com" } as DriveAccount;

const action = (id: string) =>
	document.querySelector<HTMLElement>(`[data-ui-action="${id}"]`);
async function settle() {
	for (let i = 0; i < 4; i++) {
		await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
	}
}
async function click(id: string) {
	const element = action(id);
	expect(element, id).not.toBeNull();
	await act(async () => element?.click());
	await settle();
}

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
	vi.clearAllMocks();
	h.gdriveList.mockResolvedValue(page());
	h.gdriveAccounts.mockResolvedValue([
		{ ...account, status: "connected", connectionGeneration: "generation-1" },
	]);
	h.bridgeRpc.mockImplementation((method: string) =>
		method === "gdrive_list"
			? Promise.resolve(page("more"))
			: Promise.reject(new Error(`unexpected ${method}`)),
	);
	host = document.createElement("div");
	document.body.append(host);
	root = createRoot(host);
});

afterEach(async () => {
	await act(async () => root.unmount());
	document.body.replaceChildren();
});

describe("the start entries", () => {
	it("are My Drive, Shared with me and Shared drives, in that order", () => {
		expect(DRIVE_SCOPES).toEqual(["myDrive", "sharedWithMe", "sharedDrives"]);
	});
});

describe("desktop Google Drive tree", () => {
	async function render() {
		let tree: ReturnType<typeof useDriveTree>;
		function Harness() {
			tree = useDriveTree(true);
			return null;
		}
		await act(async () => root.render(createElement(Harness)));
		await settle();
		return () => tree;
	}

	it("lists scope roots and child folders only when expanded", async () => {
		const tree = await render();
		const scopes = tree().driveRoots[0]?.children ?? [];
		expect(scopes.map((node) => node.name)).toEqual([
			"googleDrive.scope.myDrive",
			"googleDrive.scope.sharedWithMe",
			"googleDrive.scope.sharedDrives",
		]);
		expect(h.gdriveList).not.toHaveBeenCalled();
		h.gdriveList
			.mockResolvedValueOnce(page("more"))
			.mockResolvedValueOnce({ files: [], nextPageToken: null });
		await act(async () => tree().loadChildren(scopes[1].path));
		expect(h.gdriveList).toHaveBeenNthCalledWith(
			1,
			"acc-1",
			null,
			null,
			null,
			"sharedWithMe",
		);
		expect(h.gdriveList).toHaveBeenNthCalledWith(
			2,
			"acc-1",
			null,
			null,
			"more",
			"sharedWithMe",
		);
		const folder = tree().driveRoots[0]?.children?.[1].children?.[0];
		expect(folder?.childrenPending).toBe(true);
		await act(async () => tree().loadChildren(folder?.path ?? ""));
		expect(h.gdriveList).toHaveBeenLastCalledWith(
			"acc-1",
			"drive-1",
			null,
			null,
			"sharedWithMe",
		);
	});
});

describe("phone and tablet Drive panel", () => {
	async function render() {
		await act(async () =>
			root.render(
				createElement(DriveFiles, {
					initialAccounts: [account],
					vaultKey: "vault",
					onImported: async () => {},
				}),
			),
		);
		await settle();
	}
	const lists = () =>
		h.bridgeRpc.mock.calls
			.filter(([method]) => method === "gdrive_list")
			.map(([, params]) => params);

	it("sends the entry with every list request, including the next page", async () => {
		await render();
		expect(lists().at(-1)).toMatchObject({
			accountId: "acc-1",
			folderId: null,
			scope: "myDrive",
		});

		await click("mobile.drive.scope.sharedWithMe");
		expect(lists().at(-1)).toMatchObject({
			folderId: null,
			scope: "sharedWithMe",
		});

		await click("mobile.drive.more");
		expect(lists().at(-1)).toMatchObject({
			scope: "sharedWithMe",
			pageToken: "more",
		});
	});

	it("leaves an open folder when the entry changes", async () => {
		await render();
		await click("mobile.drive.scope.sharedDrives");
		await click("mobile.drive.folder.open");
		expect(lists().at(-1)).toMatchObject({
			folderId: "drive-1",
			scope: "sharedDrives",
		});
		expect(action("mobile.drive.back")).not.toBeNull();

		await click("mobile.drive.scope.myDrive");
		expect(lists().at(-1)).toMatchObject({ folderId: null, scope: "myDrive" });
		expect(action("mobile.drive.back")).toBeNull();
	});
});
