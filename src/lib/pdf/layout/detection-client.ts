import type {
	AiErrorReason,
	LayoutDetection,
	LayoutDetectionInput,
	PipelineProgress,
} from "@embedpdf/ai";
import { Task } from "@embedpdf/models";

export type DetectionRequest = {
	id: number;
	url: string;
	input: LayoutDetectionInput;
};
export type DetectionReply = { id: number } & (
	| { progress: PipelineProgress }
	| { result: LayoutDetection[] }
	| { error: AiErrorReason }
);

type DetectionTask = Task<LayoutDetection[], AiErrorReason, PipelineProgress>;

/** A viewer and the background analyzer can share the same session. Registry
 * teardown and task.abort() say nothing about work still executing in ORT. */
export function createDetectionClient(url: string) {
	let worker: Worker | undefined;
	let timer: ReturnType<typeof setTimeout> | undefined;
	let nextId = 0;
	let loaded = false;
	const requests = new Map<number, DetectionTask>();
	function stop(message: string) {
		clearTimeout(timer);
		worker?.terminate();
		worker = undefined;
		loaded = false;
		const failed = [...requests.values()];
		requests.clear();
		for (const task of failed)
			task.reject({ type: "inference-failed", message });
	}
	function scheduleExpiry() {
		clearTimeout(timer);
		timer = setTimeout(
			() => stop("PDF layout worker timed out"),
			requests.size ? 180_000 : 15_000,
		);
	}
	function start() {
		const current = new Worker(
			new URL("./detection.worker.ts", import.meta.url),
			{ type: "module" },
		);
		current.onerror = (event) => {
			if (current === worker) stop(event.message || "PDF layout worker failed");
		};
		current.onmessageerror = () => {
			if (current === worker) stop("Invalid PDF layout worker response");
		};
		current.onmessage = ({ data }: MessageEvent<DetectionReply>) => {
			if (current !== worker) return;
			const task = requests.get(data.id);
			if (!task) return;
			if ("progress" in data) {
				scheduleExpiry();
				task.progress(data.progress);
				return;
			}
			requests.delete(data.id);
			scheduleExpiry();
			if ("error" in data) task.reject(data.error);
			else {
				loaded = true;
				task.resolve(data.result);
			}
		};
		return current;
	}
	return {
		isLoaded: () => loaded,
		run(input: LayoutDetectionInput) {
			const id = ++nextId;
			const task: DetectionTask = new Task();
			try {
				worker ??= start();
				requests.set(id, task);
				// The caller owns imageData and reads its dimensions after inference.
				worker.postMessage({ id, url, input } satisfies DetectionRequest);
			} catch (error) {
				requests.delete(id);
				task.reject({ type: "inference-failed", message: String(error) });
			}
			if (worker) scheduleExpiry();
			return task;
		},
	};
}
