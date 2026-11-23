import { commands } from "@/lib/core/bindings";
import { callApi } from "@/lib/core/ipc";

export function syncManagedSkills(path: string, writingProject = false) {
	return callApi(() => commands.managedSkillsSync(path, writingProject));
}
