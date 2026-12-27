/**
 * What the sidebar lists and in what order (0.23.13): chats and boards as rows, under headings by time or in their
 * projects. Pure, so the grouping, the times and the holding still are tested (scripts/side-list.test.mjs).
 */
import type { Board, Chat, Project } from "@/lib/types";

/** A chat or a board; `key` is unique across both. */
export type SideRow = { key: string; at: number; projectId: string | null; pinned: number | null } & ({ chat: Chat; board?: undefined } | { board: Board; chat?: undefined });
export interface SideSection { id: string; rows: SideRow[] }

export const chatRow = (chat: Chat): SideRow => ({ key: `chat:${chat.id}`, at: chat.updatedAt, projectId: chat.projectId, pinned: chat.pinnedAt ?? null, chat });
/** When a board was last drawn or written on: its time in every list. A rename or a setting is not that. */
export const drawnAt = (b: { drawnAt?: number; updatedAt: number }) => b.drawnAt ?? b.updatedAt;
export const boardRow = (board: Board): SideRow => ({ key: `board:${board.id}`, at: drawnAt(board), projectId: board.projectId, pinned: board.pinnedAt ?? null, board });

/**
 * The chats that stand by themselves, and the branches and sub-agents under each. A chat whose parent is not among
 * `chats` stands by itself; so does a pinned one when `pinsApart`, where pins have a place of their own.
 */
export function chatTree(chats: Chat[], pinsApart = false): { roots: Chat[]; kids: Record<string, Chat[]> } {
  const ids = new Set(chats.map((c) => c.id));
  const roots: Chat[] = [], kids: Record<string, Chat[]> = {};
  for (const c of chats) {
    if (c.parentChatId && ids.has(c.parentChatId) && !(pinsApart && c.pinnedAt)) (kids[c.parentChatId] ??= []).push(c);
    else roots.push(c);
  }
  return { roots, kids };
}

/**
 * The chats of the Projects list, each project's as a tree: a branch hangs under its chat only when both are in it. A
 * sub-agent's chat goes under the chat it works for wherever it was left (a move once took that chat alone).
 */
export function projectTree(chats: Chat[]): { roots: Chat[]; kids: Record<string, Chat[]> } {
  const all = new Map(chats.map((c) => [c.id, c]));
  const where = (c: Chat): string => {
    const lead = c.initiatedByZoneId && c.parentChatId ? all.get(c.parentChatId) : undefined;
    return lead ? where(lead) : c.projectId ?? "";
  };
  const parts = new Map<string, Chat[]>(), roots: Chat[] = [], kids: Record<string, Chat[]> = {};
  for (const c of chats) { const at = where(c); (parts.get(at) ?? parts.set(at, []).get(at)!).push(c); }
  for (const part of parts.values()) { const t = chatTree(part); roots.push(...t.roots); Object.assign(kids, t.kids); }
  return { roots, kids };
}

/** Does `has` say yes to any chat under this one, at any depth? For a row whose branches and sub-agents are folded away. */
export const under = (kids: Record<string, Chat[]>, id: string, has: (id: string) => boolean): boolean =>
  (kids[id] ?? []).some((k) => has(k.id) || under(kids, k.id, has));

/** Chats and boards in one list, newest first. */
export const mix = (chats: Chat[], boards: Board[]): SideRow[] => [...chats.map(chatRow), ...boards.map(boardRow)].sort((a, b) => b.at - a.at);

const dayStart = (at: number) => { const d = new Date(at); return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime(); };
/** Whole days before today, by the calendar and across a clock change; 0 for today and for a clock that runs ahead. */
const daysAgo = (at: number, now: number) => Math.max(0, Math.round((dayStart(now) - dayStart(at)) / 86_400_000));
/** Since Monday, and yesterday whatever day it is. */
const thisWeek = (days: number, now: number) => days === 1 || days <= (new Date(now).getDay() + 6) % 7;

export const HEADINGS: Record<string, string> = { pinned: "Pinned", today: "Today", week: "This week", earlier: "Earlier" };

/** The same rows with the pinned ones on top, the latest pinned first; the rest as they were. */
export const pinsFirst = (rows: SideRow[]): SideRow[] => [...rows.filter((r) => r.pinned).sort((a, b) => b.pinned! - a.pinned!), ...rows.filter((r) => !r.pinned)];

/** Recent: pins first, the latest pinned on top (they stay put while work goes on), then the rest by when. `rows` are newest first. */
export function recentSections(rows: SideRow[], now: number): SideSection[] {
  const by: Record<string, SideRow[]> = { pinned: [], today: [], week: [], earlier: [] };
  for (const r of rows) {
    const days = daysAgo(r.at, now);
    by[r.pinned ? "pinned" : days === 0 ? "today" : thisWeek(days, now) ? "week" : "earlier"].push(r);
  }
  by.pinned = pinsFirst(by.pinned);
  return Object.entries(by).flatMap(([id, rs]) => (rs.length ? [{ id, rows: rs }] : []));
}

/** The rows of a list by project ("" for none), each still newest first. */
export function byProject(rows: SideRow[]): Map<string, SideRow[]> {
  const m = new Map<string, SideRow[]>();
  for (const r of rows) (m.get(r.projectId ?? "") ?? m.set(r.projectId ?? "", []).get(r.projectId ?? "")!).push(r);
  return m;
}

/** Projects by last use: their newest chat or board, else when they were made. Same time: by name. */
export function projectSections(projects: Project[], rows: Map<string, SideRow[]>): SideSection[] {
  const used = (p: Project) => rows.get(p.id)?.[0]?.at ?? p.createdAt;
  return [...projects].sort((a, b) => used(b) - used(a) || a.name.localeCompare(b.name)).map((p) => ({ id: p.id, rows: rows.get(p.id) ?? [] }));
}

// Kept: making one of these for every row is most of what a list of thousands would cost.
const clock = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });
const weekday = new Intl.DateTimeFormat(undefined, { weekday: "short" });
const date = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short" });
const dated = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short", year: "numeric" });

/** 9:40 today (in the system's own clock format), Tue this week, 18 Dec earlier. */
export function shortTime(at: number, now: number): string {
  const days = daysAgo(at, now);
  if (days === 0) return clock.format(at);
  if (thisWeek(days, now)) return weekday.format(at);
  return (new Date(at).getFullYear() === new Date(now).getFullYear() ? date : dated).format(at);
}

const orderOf = (s: SideSection[]) => s.map((x) => `${x.id}\n${x.rows.map((r) => r.key).join("\n")}`).join("\n\n");

/** What the list is made of: each comes in its own time when the app opens. */
const KINDS: ((s: SideSection) => boolean)[] = [(s) => s.rows.some((r) => r.board), (s) => s.rows.some((r) => !r.board), (s) => !!s.id];

/**
 * The list while the pointer is over it: the order it had, with what its rows say now, so nothing moves from under a
 * click. What is gone goes; what is new waits until the pointer leaves. A pin or a move to a project is the user's own
 * and shows at once, and so do the chats, boards or projects that have only now been read. The new list itself when nothing moved.
 */
export function holdStill(shown: SideSection[], next: SideSection[]): SideSection[] {
  if (shown === next || orderOf(shown) === orderOf(next)) return next;
  if (KINDS.some((has) => next.some(has) && !shown.some(has))) return next;
  const now = new Map(next.flatMap((s) => s.rows).map((r) => [r.key, r]));
  const sections = new Set(next.map((s) => s.id));
  if (shown.some((s) => s.rows.some((r) => { const n = now.get(r.key); return n && (!n.pinned !== !r.pinned || n.projectId !== r.projectId); }))) return next;
  return shown
    .map((s) => ({ id: s.id, rows: s.rows.flatMap((r) => now.get(r.key) ?? []) }))
    .filter((s) => s.rows.length > 0 || sections.has(s.id));
}

/** Whether a project is unfolded: as the user last left it, else only the current one. */
export const projectOpen = (id: string, current: string | null, opened: ReadonlySet<string>, folded: ReadonlySet<string>) =>
  opened.has(id) || (id === current && !folded.has(id));
