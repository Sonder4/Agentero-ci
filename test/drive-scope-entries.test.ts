// @vitest-environment happy-dom
// Google Drive start entries: My Drive / Shared with me / Shared drives, in the
// desktop Settings browser and in the bridge panel the phone and tablet share.
// Switching an entry asks for that entry's list and leaves any open folder;
// an open folder and "Load more" keep the entry the list came from.
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const h = vi.hoisted(() => ({
	bridgeRpc: vi.fn(),
	gdriveList: vi.fn(),
	notifyError: vi.fn(),
}));

vi.mock("react-i18next", async (importOriginal) => ({
	...(await importOriginal<typeof import("react-i18next")>()),
	useTranslation: () => ({ t: (key: string) => key }),
}));
vi.mock("@/lib/bridge/client", async (importOriginal) => ({
	...(await importOriginal<typeof import("@/lib/bridge/client")>()),
	bridgeRpc: h.bridgeRpc,
}));
vi.mock("@/lib/google-drive/api", async (importOriginal) => ({
	...(await importOriginal<typeof import("@/lib/google-drive/api")>()),
	gdriveList: h.gdriveList,
}));
vi.mock("@/lib/core/notify", async (importOriginal) => ({
	...(await importOriginal<typeof import("@/lib/core/notify")>()),
	notifyError: h.notifyError,
}));

import { DriveFiles } from "@/components/mobile/mobile-drive";
import { GoogleDriveBrowser } from "@/components/settings/panes/general/google-drive-browser";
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

describe("desktop Google Drive browser", () => {
	async function render() {
		await act(async () =>
			root.render(
				createElement(GoogleDriveBrowser, {
					accountId: "acc-1",
					vaultPath: "D:/vault",
					disabled: false,
				}),
			),
		);
		await settle();
	}
	/** [folderId, search, pageToken, scope] of the last list request. */
	const last = () => h.gdriveList.mock.calls.at(-1)?.slice(1);

	it("starts in My Drive and switches entry on click", async () => {
		await render();
		expect(last()).toEqual([null, null, null, "myDrive"]);
		expect(
			action("googleDrive.browser.scope.myDrive")?.getAttribute("aria-pressed"),
		).toBe("true");

		await click("googleDrive.browser.scope.sharedWithMe");
		expect(last()).toEqual([null, null, null, "sharedWithMe"]);
		expect(
			action("googleDrive.browser.scope.sharedWithMe")?.getAttribute(
				"aria-pressed",
			),
		).toBe("true");
		expect(
			action("googleDrive.browser.scope.myDrive")?.getAttribute("aria-pressed"),
		).toBe("false");

		await click("googleDrive.browser.scope.sharedDrives");
		expect(last()).toEqual([null, null, null, "sharedDrives"]);
	});

	it("opens a shared drive as a folder and leaves it when the entry changes", async () => {
		await render();
		await click("googleDrive.browser.scope.sharedDrives");
		await click("googleDrive.browser.open");
		expect(last()).toEqual(["drive-1", null, null, "sharedDrives"]);
		expect(action("googleDrive.browser.up")).not.toBeNull();

		await click("googleDrive.browser.scope.myDrive");
		expect(last()).toEqual([null, null, null, "myDrive"]);
		expect(action("googleDrive.browser.up")).toBeNull();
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
