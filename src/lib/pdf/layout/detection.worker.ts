import { LayoutDetectionPipeline } from "@embedpdf/ai";
import { type AiRuntime, createAiRuntime } from "@embedpdf/ai/web";
import type { DetectionReply, DetectionRequest } from "./detection-client";

const scope = self as unknown as {
	onmessage: (event: MessageEvent<DetectionRequest>) => void;
	postMessage: (message: DetectionReply) => void;
};
const pipeline = new LayoutDetectionPipeline();
let runtime: AiRuntime | undefined;

// Inside a worker ORT runs WASM here, without its window-level proxy worker.
// Terminating this worker reclaims both the model and the WASM heap.
scope.onmessage = ({ data: { id, url, input } }) => {
	runtime ??= createAiRuntime({
		backend: "wasm",
		cache: false,
		models: { [pipeline.modelId]: { url } },
	});
	const task = runtime.run(pipeline, input);
	task.onProgress((progress) => scope.postMessage({ id, progress }));
	task.wait(
		(result) => scope.postMessage({ id, result }),
		(error) => scope.postMessage({ id, error: error.reason }),
	);
};
