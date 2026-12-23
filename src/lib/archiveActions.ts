/** Archive and bring back, with the Undo notice (lib/archive.ts says what an archived thing drops out of). */
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import { reportError, undoNotice } from "@/lib/reportError";
import type { Project } from "@/lib/types";

const title = (name: string | undefined) => `“${name?.trim() || "Untitled chat"}”`;

export async function setChatArchived(chatId: string, archived: boolean) {
  await api.setChatArchived(chatId, archived);
  await useApp.getState().refreshChats();
}

/** A chat the lists don't show comes back with whatever took it: itself, the chats it hangs under, its project. */
export async function bringBack(chatId: string) {
  const { chats, projects } = useApp.getState();
  for (let c = chats.find((x) => x.id === chatId); c; c = chats.find((x) => x.id === c!.parentChatId)) {
    if (c.archivedAt) await api.setChatArchived(c.id, false);
    const project = projects.find((p) => p.id === c!.projectId);
    if (project?.archivedAt) await setProjectArchived(project, false);
  }
  await useApp.getState().refreshChats();
}

export function archiveChat(chatId: string) {
  const name = useApp.getState().chats.find((c) => c.id === chatId)?.title;
  void setChatArchived(chatId, true).then(
    () => undoNotice(`Archived ${title(name)}`, () => void setChatArchived(chatId, false).catch(reportError("Couldn't bring it back"))),
    reportError("Couldn't archive the chat"),
  );
}

export async function setProjectArchived(project: Project, archived: boolean) {
  await api.upsertProject({ id: project.id, name: project.name, archived });
  await useApp.getState().refreshProjects();
}

/** Whether anything would go on running by itself in or into this project. */
async function hasAutomations(projectId: string): Promise<boolean> {
  const chats = new Set(useApp.getState().chats.filter((c) => c.projectId === projectId).map((c) => c.id));
  const [triggers, runs] = await Promise.all([api.listTriggers().catch(() => []), api.listScheduledRuns().catch(() => [])]);
  return [...triggers, ...runs].some((r) => r.enabled && (r.projectId === projectId || ("chatId" in r && !!r.chatId && chats.has(r.chatId))));
}

export function archiveProject(project: Project) {
  void setProjectArchived(project, true).then(async () => {
    const running = await hasAutomations(project.id);
    undoNotice(
      `Archived “${project.name}” and its chats.${running ? " Its automations keep running." : ""}`,
      () => void setProjectArchived(project, false).catch(reportError("Couldn't bring it back")),
    );
  }, reportError("Couldn't archive the project"));
}
