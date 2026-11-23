import type { UpdateStatus } from "@/lib/core/bindings";

export type UpdatePhase = UpdateStatus["phase"] | "unsupported";
export type UpdateSnapshot = Omit<UpdateStatus, "phase"> & {
	phase: UpdatePhase;
};
