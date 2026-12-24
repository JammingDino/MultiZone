/**
 * Archive (0.23.13): a chat or project out of the lists, keeping everything. The store holds every row,
 * archived ones too, so a lookup by id still works; a list of chats or projects asks here.
 */
import type { Chat, Project } from "@/lib/types";

/** One answer for each pair of lists, so a selector returns the same thing until one of them changes, and asking costs nothing. */
const goneOf = new WeakMap<Chat[], WeakMap<Project[], Set<string>>>();
const liveOf = new WeakMap<Set<string>, Chat[]>();
const liveProjectsOf = new WeakMap<Project[], Project[]>();

/** Every chat that is out of the lists: archived itself, with its project, or with the chat it hangs under. */
export function goneChats(chats: Chat[], projects: Project[]): Set<string> {
  let by = goneOf.get(chats);
  if (!by) goneOf.set(chats, (by = new WeakMap()));
  let gone = by.get(projects);
  if (gone) return gone;
  const goneProjects = new Set(projects.filter((p) => p.archivedAt).map((p) => p.id));
  by.set(projects, (gone = new Set<string>()));
  const kids = new Map<string, string[]>();
  for (const c of chats) {
    if (c.archivedAt || (c.projectId && goneProjects.has(c.projectId))) gone.add(c.id);
    if (c.parentChatId) (kids.get(c.parentChatId) ?? kids.set(c.parentChatId, []).get(c.parentChatId)!).push(c.id);
  }
  // A Set visits what is added while it is walked, so this reaches every depth.
  for (const id of gone) for (const k of kids.get(id) ?? []) gone.add(k);
  return gone;
}

/** The chats the lists show. */
export function liveChats(chats: Chat[], projects: Project[]): Chat[] {
  const gone = goneChats(chats, projects);
  if (!gone.size) return chats;
  let live = liveOf.get(gone);
  if (!live) liveOf.set(gone, (live = chats.filter((c) => !gone.has(c.id))));
  return live;
}

/** A picker's chats: those in the lists, and the one it already holds. */
export function pickableChats(chats: Chat[], projects: Project[], keep?: string | null): Chat[] {
  const live = liveChats(chats, projects);
  const kept = keep && !live.some((c) => c.id === keep) ? chats.find((c) => c.id === keep) : undefined;
  return kept ? [...live, kept] : live;
}

/** The projects the lists and pickers show; `keep` is one a picker already holds, shown even when archived. */
export function liveProjects(projects: Project[], keep?: string | null): Project[] {
  let live = liveProjectsOf.get(projects);
  if (!live) liveProjectsOf.set(projects, (live = projects.some((p) => p.archivedAt) ? projects.filter((p) => !p.archivedAt) : projects));
  if (!keep || live.some((p) => p.id === keep)) return live;
  return projects.filter((p) => !p.archivedAt || p.id === keep);
}

const NO_PROJECTS: Project[] = [];

/** A project's chats, sub-agents' too, as the sidebar lists them; without those archived by themselves or with the chat they hang under: what its page shows, archived or not. */
export function chatsIn(projectId: string, chats: Chat[]): Chat[] {
  return liveChats(chats, NO_PROJECTS).filter((c) => c.projectId === projectId);
}

/** Whether an automation or a schedule runs in a project: filed there, or going into one of its chats (`its`). */
export const runsIn = (r: { projectId: string | null; chatId?: string | null }, projectId: string, its: Set<string>) =>
  r.projectId === projectId || (!!r.chatId && its.has(r.chatId));
