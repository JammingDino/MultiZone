/**
 * The home screen's list (docs/designs/home-screen.md): what needs you on top,
 * then your latest chats, boards, notebooks and goals, newest first. Pure, so
 * the choosing and ordering are tested (scripts/home-feed.test.mjs).
 */

import { goalStatus, stuckLine, waitWord } from "./goals.ts";
import type { RunNews } from "./runNews.ts";
import { drawnAt } from "./sideList.ts";

export type HomeKind = "chat" | "board" | "notebook" | "goal" | "automation" | "study";
export type NeedWhat = "approval" | "question" | "stopped" | "limit" | "review" | "capped" | "run" | "plan";

export interface HomeRow {
  key: string;
  kind: HomeKind;
  id: string;
  title: string;
  /** Where you left off: a chat's last line, a goal's progress, a board's project. */
  detail: string | null;
  at: number;
  need?: { what: NeedWhat; text: string; action: string };
  zoneId?: string | null;
  /** A goal's items done and in all. */
  progress?: [number, number];
  /** The chat an automation's run is in; none opens Automations. */
  chatId?: string | null;
}

export interface FeedChat {
  id: string; title: string; zoneId: string | null; projectId: string | null;
  initiatedByZoneId: string | null; updatedAt: number;
}
export interface FeedBoard { id: string; title: string; projectId: string | null; createdAt: number; updatedAt: number; drawnAt?: number; notebookId?: string }
export interface FeedGoal {
  id: string; title: string; status: string; itemsTotal: number; itemsMerged: number; openCards: number; openQuestions?: number; note?: string | null;
  updatedAt: number; leadChatId: string | null; boardId: string | null; kind: string;
}

export interface FeedInput {
  chats: FeedChat[];
  /** The backend's latest chats with words in them and their lines (`home_chats`); null until read. */
  homeChats: { id: string; line: string | null; at: number }[] | null;
  /** Locked chats: a name at most, never a line or a question. */
  locked: (id: string) => boolean;
  /** What waits for approval, per chat, as the end of "Wants to …". */
  approvals: Record<string, string[]>;
  /** The first question a chat's turn is paused on. */
  questions: Record<string, string>;
  /** Chats with a plan waiting for approval. */
  plans?: string[];
  /** Runs that stopped and wait for you: closed mid-run, provider gone, spending limit. */
  stopped: Record<string, "closed" | "outage" | "limit" | "rate" | "gave_up">;
  goals: FeedGoal[];
  /** Stopped chats whose last message had nothing back: there is nothing to resume. */
  unanswered?: Set<string>;
  boards: FeedBoard[];
  /** Automations' runs that failed or wait for you. */
  runs?: RunNews[];
  /** Study projects' cards due now, and when that was read. */
  study?: { projectId: string; due: number; at: number }[];
  projectName: (id: string | null) => string | undefined;
  lastLines: boolean;
}

const STOPPED = { closed: "Stopped when MultiZone closed", outage: "The model stopped answering", rate: "Stopped at a rate or usage limit", gave_up: "Stopped waiting for the usage limit", limit: "" };

/** How a stopped run is listed: a provider turning requests away is not one that stopped answering. */
export const stoppedAs = (r: { reason: string; error: string | null }) =>
  r.reason === "gave_up" ? "gave_up" as const : r.reason !== "outage" ? "closed" as const : /\b429\b|rate.?limit|usage limit|quota/i.test(r.error ?? "") ? "rate" as const : "outage" as const;

const UNTITLED_BOARD = /^untitled( board)?$/i;

/** Whether a chat's plan waits for the user: what this window has loaded of the chat's plan, else what the chat list said. */
export const planWaits = (loaded: Record<string, unknown>, chat: { id: string; planWaiting?: boolean } | undefined): boolean =>
  !!chat && (loaded[chat.id] !== undefined ? loaded[chat.id] !== null : !!chat.planWaiting);

/** Every row the list could show, needs first (newest first), then the rest newest first. */
export function homeRows(f: FeedInput): { needs: HomeRow[]; rest: HomeRow[] } {
  const rows: HomeRow[] = [];
  const goalChats = new Set(f.goals.map((g) => g.leadChatId).filter(Boolean));
  const goalBoards = new Set(f.goals.map((g) => g.boardId).filter(Boolean));
  const byId = new Map(f.chats.map((c) => [c.id, c]));
  const lines = new Map((f.homeChats ?? []).map((h) => [h.id, h]));
  // Until the backend answers, the store's chats stand in (no lines, empty ones included).
  const recent = f.homeChats ?? f.chats.filter((c) => !c.initiatedByZoneId).slice(0, 50).map((c) => ({ id: c.id, line: null, at: c.updatedAt }));
  const seen = new Set<string>();
  const chatRow = (c: FeedChat, at: number): HomeRow => {
    const locked = f.locked(c.id);
    const line = !locked && f.lastLines ? lines.get(c.id)?.line ?? null : null;
    return { key: `chat:${c.id}`, kind: "chat", id: c.id, title: c.title, detail: line ?? f.projectName(c.projectId) ?? null, at, zoneId: c.zoneId };
  };
  // Chats waiting for you come first wherever they are in the history.
  for (const id of new Set([...Object.keys(f.approvals), ...Object.keys(f.questions), ...(f.plans ?? []), ...Object.keys(f.stopped)])) {
    const c = byId.get(id);
    if (!c || goalChats.has(id)) continue;
    const locked = f.locked(id);
    const row = chatRow(c, c.updatedAt);
    const tool = f.approvals[id]?.[0];
    const q = f.questions[id];
    const stop = f.stopped[id];
    row.need = tool
      ? { what: "approval", text: locked ? "Waiting for your approval" : `Wants to ${tool}`, action: "Review" }
      : q !== undefined
      ? { what: "question", text: locked ? "Asks you something" : `Asks: ${q}`, action: "Answer" }
      : f.plans?.includes(id)
      ? { what: "plan", text: "A plan is waiting for you", action: "Review" }
      : stop === "limit"
      ? { what: "limit", text: "Stopped at its token limit", action: "Open" }
      : { what: "stopped", text: STOPPED[stop!], action: stop === "gave_up" || f.unanswered?.has(id) ? "Try again" : "Resume" };
    rows.push(row);
    seen.add(id);
  }
  // An automation's run by the automation's name: its chat's own line is the prompt, which says nothing of how it went.
  for (const n of f.runs ?? []) {
    if (n.chatId && seen.has(n.chatId)) continue;
    const locked = !!n.chatId && f.locked(n.chatId);
    const text = !locked ? n.text : n.what === "waiting" ? "Waiting for you" : "Last run failed";
    rows.push({
      key: `run:${n.runId}`, kind: "automation", id: n.triggerId, title: n.name, detail: text, at: n.at, chatId: n.chatId,
      ...(n.what === "waiting" && { need: { what: "run" as const, text, action: "Answer" } }),
    });
    if (n.chatId) seen.add(n.chatId);
  }
  for (const h of recent) {
    const c = byId.get(h.id);
    if (!c || seen.has(c.id) || goalChats.has(c.id) || c.initiatedByZoneId) continue;
    rows.push(chatRow(c, h.at));
  }
  for (const b of f.boards) {
    if (goalBoards.has(b.id)) continue;
    // An untitled board nobody drew on is not work to carry on with.
    if (!b.notebookId && UNTITLED_BOARD.test(b.title.trim()) && drawnAt(b) <= b.createdAt) continue;
    const where = f.projectName(b.projectId);
    rows.push({
      key: `board:${b.id}`, kind: b.notebookId ? "notebook" : "board", id: b.id, title: b.title, at: drawnAt(b),
      detail: b.notebookId ? (where ? `Board with a notebook, in ${where}` : "Board with a notebook") : where ? `Board in ${where}` : "Board",
    });
  }
  for (const g of f.goals) {
    const stuck = stuckLine(g);
    const row: HomeRow = {
      key: `goal:${g.id}`, kind: "goal", id: g.id, title: g.title, at: g.updatedAt, progress: [g.itemsMerged, g.itemsTotal],
      detail: `${stuck ?? goalStatus(g)}${g.itemsTotal ? ` · ${g.itemsMerged} of ${g.itemsTotal} ${g.kind === "general" ? "done" : "merged"}` : ""}`,
    };
    if (g.openCards > 0) row.need = { what: "review", text: g.openQuestions && stuck ? (stuck.startsWith("Waiting: ") ? `${waitWord(g.openQuestions, g.openQuestions)} · ${stuck}` : stuck) : waitWord(g.openCards, g.openQuestions), action: g.openQuestions ? "Answer" : "Review" };
    else if (g.status === "capped") row.need = { what: "capped", text: "Stopped at its spending limit", action: "Open" };
    rows.push(row);
  }
  for (const s of f.study ?? []) {
    if (s.due <= 0) continue;
    rows.push({ key: `study:${s.projectId}`, kind: "study", id: s.projectId, title: `${s.due} card${s.due === 1 ? "" : "s"} due`, detail: f.projectName(s.projectId) ?? null, at: s.at });
  }
  const newest = (a: HomeRow, b: HomeRow) => b.at - a.at;
  return { needs: rows.filter((r) => r.need).sort(newest), rest: rows.filter((r) => !r.need).sort(newest) };
}

/** Up to three that need you, then the newest; `limit` rows in all. */
export function pickRows(all: { needs: HomeRow[]; rest: HomeRow[] }, limit: number): HomeRow[] {
  const top = all.needs.slice(0, 3);
  const others = [...all.needs.slice(3), ...all.rest].sort((a, b) => b.at - a.at);
  return [...top, ...others].slice(0, Math.max(top.length, limit));
}

/** Rows that fit under the box (about 360 px above the list, 52 a row): the setting, or 3 to 8. */
export function rowsFor(paneHeight: number, setting: number): number {
  if (setting > 0) return Math.min(setting, 30);
  return Math.max(3, Math.min(8, Math.floor((paneHeight - 360) / 52)));
}

export type TryKind = "side" | "file" | "research" | "board" | "meeting" | "goal";
const TRY_ORDER: TryKind[] = ["side", "file", "research", "board", "meeting", "goal"];

/** "Try one of these" for the free rows: kinds you have not used yet first; they give way as your own rows arrive. */
export function tryRows(own: HomeRow[], hasGoal: boolean, free: number, hasSide = false): TryKind[] {
  const used = new Set<TryKind>();
  if (own.some((r) => r.kind === "board")) used.add("board");
  if (own.some((r) => r.kind === "notebook")) used.add("meeting");
  if (hasGoal) used.add("goal");
  if (hasSide) used.add("side");
  const order = [...TRY_ORDER.filter((k) => !used.has(k)), ...TRY_ORDER.filter((k) => used.has(k))];
  return free > 0 && own.length < 5 ? order.slice(0, free) : [];
}

/** "12 min", "3 h", "Yesterday", "Tue", "12 Dec". */
export function relTime(at: number, now: number): string {
  const min = Math.max(0, Math.round((now - at) / 60_000));
  if (min < 1) return "Now";
  if (min < 60) return `${min} min`;
  const d = new Date(at), n = new Date(now);
  const days = Math.round((new Date(n.toDateString()).getTime() - new Date(d.toDateString()).getTime()) / 86_400_000);
  if (days === 0) return `${Math.round(min / 60)} h`;
  if (days === 1) return "Yesterday";
  if (days < 7) return d.toLocaleDateString(undefined, { weekday: "short" });
  return d.toLocaleDateString(undefined, { day: "numeric", month: "short", ...(d.getFullYear() !== n.getFullYear() && { year: "numeric" }) });
}

/** The heading a time falls under in a long list: Today, Yesterday, This week, Last week, then its month. */
export function timeGroup(at: number, now: number): string {
  const d = new Date(at), n = new Date(now);
  const days = Math.round((new Date(n.toDateString()).getTime() - new Date(d.toDateString()).getTime()) / 86_400_000);
  if (days <= 0) return "Today";
  if (days === 1) return "Yesterday";
  const sinceMonday = (n.getDay() + 6) % 7;
  if (days <= sinceMonday) return "This week";
  if (days <= sinceMonday + 7) return "Last week";
  return d.toLocaleDateString(undefined, { month: "long", ...(d.getFullYear() !== n.getFullYear() && { year: "numeric" }) });
}

export interface DayEvent {
  key: string; at: number; row?: HomeRow;
  /** The goal card this is, for a goal's question, finished item or check-in. */
  card?: { goalId: string; goalTitle: string; kind: string; title: string; question: string | null; open: boolean };
}

/** The day so far (picked Goal): what happened, newest first, grouped by day; three days at most. */
export function dayLog(rows: HomeRow[], cards: NonNullable<DayEvent["card"] & { id: string; at: number }>[], now: number): { label: string; events: DayEvent[] }[] {
  const since = new Date(new Date(now).toDateString()).getTime() - 2 * 86_400_000;
  // A goal's check-ins say the same thing over: its latest is enough. And what needs you is never pushed out by what doesn't.
  const latest = new Map<string, number>();
  for (const c of cards) if (c.kind === "checkin") latest.set(c.goalId, Math.max(latest.get(c.goalId) ?? 0, c.at));
  const needs = (e: DayEvent) => (e.card?.kind === "question" && e.card.open) || !!e.row?.need;
  const events: DayEvent[] = [
    ...rows.filter((r) => r.at >= since || r.need).map((r) => ({ key: r.key, at: r.need ? Math.max(r.at, since) : r.at, row: r })),
    ...cards.filter((c) => (c.at >= since || c.open) && (c.kind !== "checkin" || c.at === latest.get(c.goalId))).map(({ id, at, ...card }) => ({ key: `card:${id}`, at, card })),
  ].sort((a, b) => Number(needs(b)) - Number(needs(a)) || b.at - a.at).slice(0, 14).sort((a, b) => b.at - a.at);
  const groups: { label: string; events: DayEvent[] }[] = [];
  for (const e of events) {
    const label = dayLabel(e.at, now);
    const last = groups[groups.length - 1];
    if (last?.label === label) last.events.push(e);
    else groups.push({ label, events: [e] });
  }
  return groups;
}

function dayLabel(at: number, now: number): string {
  const day = (t: number) => new Date(t).toDateString();
  if (day(at) === day(now)) return "Today";
  if (day(at) === day(new Date(now).setDate(new Date(now).getDate() - 1))) return "Yesterday"; // by the calendar: a day may be 23 or 25 hours
  return new Date(at).toLocaleDateString(undefined, { weekday: "long" });
}
