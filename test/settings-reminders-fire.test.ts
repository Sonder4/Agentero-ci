import { beforeEach, describe, expect, it, vi } from "vitest";

const notifyReminder = vi.fn();
const openSettingsWindow = vi.fn();
const platform = vi.hoisted(() => ({ tablet: false, mobile: false }));

vi.mock("@/lib/core/tauri", async (original) => ({
	...(await original<typeof import("@/lib/core/tauri")>()),
	isMobileApp: () => platform.mobile,
	isTabletWorkspace: () => platform.tablet,
	isTauri: () => true,
}));
vi.mock("@/lib/core/notify", () => ({
	notifyReminder: (...args: unknown[]) => notifyReminder(...args),
	setNetworkFailureReporter: vi.fn(),
}));
vi.mock("@/lib/shell/settings-window", async (original) => ({
	...(await original<typeof import("@/lib/shell/settings-window")>()),
	openSettingsWindow: (...args: unknown[]) => openSettingsWindow(...args),
}));
vi.mock("@/i18n", () => ({
	default: { t: (key: string) => key },
}));

type ReminderModule = typeof import("@/lib/settings/reminders");

async function load(): Promise<{
	settingsStore: typeof import("@/lib/settings/react-store").settingsStore;
	reminders: ReminderModule;
}> {
	vi.resetModules();
	const { settingsStore } = await import("@/lib/settings/react-store");
	const reminders = await import("@/lib/settings/reminders");
	return { settingsStore, reminders };
}

beforeEach(() => {
	platform.tablet = false;
	platform.mobile = false;
	notifyReminder.mockClear();
	openSettingsWindow.mockClear();
});

describe("layout reminder firing", () => {
	it("skips the local-model reminder on tablets without suppressing network reminders", async () => {
		platform.tablet = true;
		const { settingsStore, reminders } = await load();
		const settings = settingsStore.getState();
		settingsStore.setState({
			layout: { ...settings.layout, backend: "local" },
			dismissedReminders: [],
			networkProxyEnabled: false,
		});

		reminders.maybeShowLayoutLocalModelReminder();
		expect(notifyReminder).not.toHaveBeenCalled();
		reminders.reportNetworkFailure();
		expect(notifyReminder).toHaveBeenCalledOnce();
	});

	it("fires once per session for the local backend", async () => {
		const { settingsStore, reminders } = await load();
		const s = settingsStore.getState();
		settingsStore.setState(
			{
				...s,
				layout: { ...s.layout, backend: "local" },
				dismissedReminders: [],
			},
			true,
		);

		reminders.maybeShowLayoutLocalModelReminder();
		expect(notifyReminder).toHaveBeenCalledTimes(1);
		reminders.maybeShowLayoutLocalModelReminder();
		expect(notifyReminder).toHaveBeenCalledTimes(1);
	});

	it("skips a remote backend and a dismissed reminder", async () => {
		const { settingsStore, reminders } = await load();
		const s = settingsStore.getState();
		settingsStore.setState(
			{
				...s,
				layout: { ...s.layout, backend: "paddle" },
				dismissedReminders: [],
			},
			true,
		);
		reminders.maybeShowLayoutLocalModelReminder();
		expect(notifyReminder).not.toHaveBeenCalled();

		settingsStore.setState(
			{
				...settingsStore.getState(),
				layout: { ...s.layout, backend: "local" },
				dismissedReminders: ["network-proxy"],
			},
			true,
		);
		reminders.reportNetworkFailure();
		expect(notifyReminder).not.toHaveBeenCalled();
	});
});

async function loadWithProxyOff() {
	const loaded = await load();
	const s = loaded.settingsStore.getState();
	loaded.settingsStore.setState(
		{
			...s,
			layout: { ...s.layout, backend: "local" },
			dismissedReminders: [],
			networkProxyEnabled: false,
		},
		true,
	);
	return loaded.reminders;
}

describe("reminders on the phone", () => {
	it("does not show the local-model reminder", async () => {
		platform.mobile = true;
		const reminders = await loadWithProxyOff();
		reminders.maybeShowLayoutLocalModelReminder();
		expect(notifyReminder).not.toHaveBeenCalled();
	});

	it("shows the network reminder without a settings action", async () => {
		platform.mobile = true;
		const reminders = await loadWithProxyOff();
		reminders.reportNetworkFailure();
		expect(notifyReminder).toHaveBeenCalledOnce();
		const [title, options] = notifyReminder.mock.calls[0];
		expect(title).toBe("app:reminders.networkProxy.title");
		expect(options.actionLabel).toBeUndefined();
		expect(options.onAction).toBeUndefined();
		// "Don't remind again" stays.
		expect(options.onDismiss).toBeTypeOf("function");
	});
});

describe("network reminder on desktop and tablet", () => {
	it.each([
		["desktop", false, false],
		["tablet", true, true],
	])("keeps the settings action on the %s", async (_name, mobile, tablet) => {
		platform.mobile = mobile;
		platform.tablet = tablet;
		const reminders = await loadWithProxyOff();
		reminders.reportNetworkFailure();
		const [, options] = notifyReminder.mock.calls[0];
		expect(options.actionLabel).toBe("app:reminders.networkProxy.openSettings");
		options.onAction();
		expect(openSettingsWindow).toHaveBeenCalledWith("general");
	});

	it("still shows the local-model reminder on the desktop", async () => {
		const reminders = await loadWithProxyOff();
		reminders.maybeShowLayoutLocalModelReminder();
		expect(notifyReminder).toHaveBeenCalledOnce();
		const [, options] = notifyReminder.mock.calls[0];
		options.onAction();
		expect(openSettingsWindow).toHaveBeenCalledWith("layout");
	});
});
