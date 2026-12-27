/** Archive, delete and bring back, with the Undo notice (lib/archive.ts says what an archived thing drops out of). */
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import { reportError, undoNotice, useReported } from "@/lib/reportError";
import { computerOlderThan } from "@/lib/remote/transport";
import { holdDeleted, letGo } from "@/lib/deletedChats";
import { lockRoot } from "@/lib/chatLock";
import { runsIn } from "@/lib/archive";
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
  await api.upsertProject({ id: project.id, archived });
  await useApp.getState().refreshProjects();
}

/** Whether anything would go on running by itself in or into this project. */
async function hasAutomations(projectId: string): Promise<boolean> {
  const chats = new Set(useApp.getState().chats.filter((c) => c.projectId === projectId).map((c) => c.id));
  return (await api.listTriggers(true).catch(() => [])).some((r) => r.enabled && runsIn(r, projectId, chats));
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

/** A computer before 0.23.14 deletes at once, whatever Undo it is asked for. */
export const canUndoDelete = async (since = "0.23.14") => !(await computerOlderThan(since));

/** How long a deleted chat can be brought back, in seconds; the notice is gone a little before. */
const UNDO_SECONDS = 60;

/** What the notice on screen brings back: deletions close together share one, with one Undo for them all. */
let deletions: { chats: string[]; name: string; at: number; back: () => Promise<void> }[] = [];
let notice = 0;

/** `gone` was deleted: it leaves the lists, and the notice offers it back. */
async function deleted(gone: (typeof deletions)[number]) {
  await useApp.getState().refreshChats();
  const { items, dismiss } = useReported.getState();
  // One about to run out is no longer offered.
  deletions = [...(items.some((i) => i.id === notice) ? deletions.filter((d) => gone.at - d.at < (UNDO_SECONDS * 1000) / 2) : []), gone];
  dismiss(notice);
  const all = deletions, some = (n: number, what: string) => (n ? [`${n} ${what}${n === 1 ? "" : "s"}`] : []);
  const said = [...some(all.reduce((n, d) => n + d.chats.length, 0), "chat"), ...some(all.filter((d) => !d.chats.length).length, "project")].join(" and ");
  notice = undoNotice(all.length === 1 ? `Deleted ${gone.name}` : `Deleted ${said}`, () => void bringAllBack(all), all[0].at + (UNDO_SECONDS - 5) * 1000);
}

async function bringAllBack(all: typeof deletions) {
  deletions = [];
  for (const d of all) await d.back().catch(reportError("Couldn't bring it back"));
  const s = useApp.getState(), chats = all.flatMap((d) => d.chats);
  await Promise.all([s.refreshChats(), s.refreshProjects()]);
  letGo(chats);
  useApp.getState().reopenTabsOf(chats);
}

/** Delete a chat, with Undo. `password`: for one under a closed lock. */
export async function deleteChat(chatId: string, password?: string, studySets?: "delete" | "keep") {
  const { chats } = useApp.getState(), at = Date.now();
  const name = lockRoot(chats, chatId) ? "a locked chat" : title(chats.find((c) => c.id === chatId)?.title);
  if (!(await canUndoDelete())) {
    await api.deleteChat(chatId, password, undefined, studySets);
    return useApp.getState().refreshChats();
  }
  holdDeleted([chatId], UNDO_SECONDS);
  try { await api.deleteChat(chatId, password, UNDO_SECONDS, studySets); } catch (e) { letGo([chatId]); throw e; }
  await deleted({ chats: [chatId], name, at, back: () => api.restoreChat(chatId) });
}

/** Delete a project, with its chats or without them (they stay), with Undo. A computer before 0.23.15 has none for the second. */
export async function deleteProject(project: Project, withChats: boolean) {
  const at = Date.now(), chats = withChats ? useApp.getState().chats.filter((c) => c.projectId === project.id).map((c) => c.id) : [];
  const undo = await canUndoDelete(withChats ? undefined : "0.23.15");
  if (undo) holdDeleted(chats, UNDO_SECONDS);
  try { await api.deleteProject(project.id, withChats, undo ? UNDO_SECONDS : undefined); } catch (e) { letGo(chats); throw e; }
  if (undo) await deleted({ chats, name: chats.length ? `“${project.name}” and its chats` : `“${project.name}”`, at, back: () => api.restoreProject(project.id) });
  else await useApp.getState().refreshChats();
}
