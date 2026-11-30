import { invoke } from "@tauri-apps/api/core";
import { useEffect } from "react";
import { isTabletWorkspace, isTauri } from "@/lib/core/tauri";

let fullscreenUpdate = Promise.resolve();

export function applyAndroidTabletFullscreen(
	fullscreen: boolean,
): Promise<void> {
	if (!isTauri() || !isTabletWorkspace()) return Promise.resolve();
	fullscreenUpdate = fullscreenUpdate
		.then(() => invoke<void>("set_android_tablet_fullscreen", { fullscreen }))
		.catch((error) => {
			console.warn("[tablet] Could not update fullscreen", error);
		});
	return fullscreenUpdate;
}

export function useAndroidTabletWindow(fullscreen: boolean): void {
	useEffect(() => {
		void applyAndroidTabletFullscreen(fullscreen);
	}, [fullscreen]);

	useEffect(() => {
		if (!isTauri() || !isTabletWorkspace()) return;
		let frame = 0;
		let previous = "";
		const handles = new Set<Element>();
		const resize = new ResizeObserver(schedule);
		function update() {
			frame = 0;
			const regions = Array.from(handles, (handle) => {
				const { left, right, top, bottom, height } =
					handle.getBoundingClientRect();
				// The center of the handle is the only edge exclusion. Keep the
				// rest of the edge free for navigation even on a tall screen.
				const center = top + height / 2;
				return [
					left - 4,
					Math.max(top, center - 36),
					right + 4,
					Math.min(bottom, center + 36),
				];
			});
			const payload = { regions, viewportWidth: window.innerWidth };
			const signature = JSON.stringify(payload);
			if (signature === previous) return;
			previous = signature;
			void invoke("set_android_gesture_regions", payload).catch((error) => {
				console.warn("[tablet] Could not update edge gesture regions", error);
			});
		}
		function schedule() {
			if (!frame) frame = window.requestAnimationFrame(update);
		}
		function refreshHandles() {
			const next = new Set(
				document.querySelectorAll(
					'[data-tablet-gesture-handle]:not([aria-disabled="true"])',
				),
			);
			for (const handle of handles) {
				if (next.has(handle)) continue;
				resize.unobserve(handle);
				handles.delete(handle);
			}
			for (const handle of next) {
				if (handles.has(handle)) continue;
				handles.add(handle);
				resize.observe(handle);
			}
			schedule();
		}
		const workspace = document.querySelector("[data-tablet-workspace]");
		const panels = workspace?.querySelector("[data-group]");
		const observer = new MutationObserver(observePanels);
		function observePanels() {
			observer.disconnect();
			if (panels) {
				observer.observe(panels, { childList: true });
				for (const child of panels.children) {
					observer.observe(child, {
						attributes: true,
						attributeFilter: ["style", "data-tablet-gesture-handle"],
					});
				}
			}
			refreshHandles();
		}
		if (workspace) resize.observe(workspace);
		window.addEventListener("resize", schedule);
		observePanels();
		return () => {
			observer.disconnect();
			resize.disconnect();
			window.removeEventListener("resize", schedule);
			window.cancelAnimationFrame(frame);
		};
	}, []);
}
