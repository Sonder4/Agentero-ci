import { createContext } from "react";
import { getPlatformOS, isMobileApp } from "@/lib/core/tauri";

export const linuxPdf = getPlatformOS() === "linux" && !isMobileApp();
export const FastPdfScroll = createContext(false);

/** Only sustained rapid movement should interrupt raster work. A single
 * jump, a wheel tick or slow reading must still render sharp text. */
export function trackPdfMotion(publish: (fast: boolean) => void) {
	let last: { x: number; y: number; time: number } | undefined;
	let timer: ReturnType<typeof setTimeout> | undefined;
	const stop = () => {
		last = undefined;
		if (timer === undefined) return;
		clearTimeout(timer);
		timer = undefined;
		publish(false);
	};
	return {
		sample(x: number, y: number, time: number) {
			const prev = last;
			last = { x, y, time };
			if (!prev) return;
			const dt = time - prev.time;
			const distance = Math.max(Math.abs(x - prev.x), Math.abs(y - prev.y));
			if (
				dt <= 0 ||
				dt > 190 ||
				distance < dt * (timer === undefined ? 1.5 : 0.75)
			)
				return;
			if (timer === undefined) publish(true);
			else clearTimeout(timer);
			timer = setTimeout(stop, 120);
		},
		stop,
	};
}
