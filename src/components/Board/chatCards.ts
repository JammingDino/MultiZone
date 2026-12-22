// Chats as live cards on a board (The Grid, step 1: docs/designs/grid-on-boards.md, r29-grid.md). The board stores which
// chat, where and how big ({t: "chat"} items); this lays each one out over the board's canvas as a card of real text,
// sized by its width on screen, and keeps it up to date from the store. Three rules from the speed trial
// (scripts/perf/grid-trial.mjs) keep it within 4.17 ms a frame at 4K:
//   1. While the view moves, every card slides and scales as a picture of the last layout (one layer, one transform).
//      0.1 s after it stops they are laid out again for the new size, one a frame (a few far ones), nearest the middle first.
//      A glide to somewhere (a hop, "N need you") lays out at once what it will bring into sight that isn't yet (ahead).
//   2. A card holds only the end of its chat that fits, not the whole answer.
//   3. A card shows new words at most `gridCardUpdatesPerSecond` (4) times a second, one card a frame; nothing runs while
//      nothing changes (no frame loop, no timer), and nothing at all while the board is behind another tab.
// Step 2, cards you use: a card you click into gets the real chat (components/Chat/ChatPanel ChatInCard, put in by the
// board through a portal) in a layer of its own over the still cards. The last `gridLiveWindows` (4) you used stay ready;
// only the one you are in takes the pointer, the wheel and the keys. While the view moves a real chat slides and scales as a
// picture (one transform); it is laid out for its new size once the view is still.
// Step 5, review cards: what waits for your yes, beside its chat or goal, drawn once it is big enough to answer on. Further out
// the chat's own card says "Needs you" (a goal's band, how many are ready), so each waiting chat is one thing on the board.
// Step 7, windows: any tab of the app ({t: "window", tab, chat?}) as a card. Far out it is a picture of itself: a still copy of
// what it last showed (taken when it stops being real, or once, quietly, when the board first shows it). In sight at reading
// size once the view is still it becomes real (components/Chat/ChatPanel WindowInCard, through the same portal as a chat),
// sharing the `gridLiveWindows` places with the chats in use; it takes the pointer and the keys only once clicked into.
import { useApp, type StreamingState, type ThemePrefs } from "@/store/app";
import { isLockedNow, useChatLocks } from "@/lib/chatLock";
import * as api from "@/lib/tauri";
import { isNotFound } from "@/lib/goneIsDone";
import { bounds, type View } from "@/lib/board";
import type { BoardAuto, BoardChat, BoardGoal, BoardItem, BoardWidget, BoardWindow, Chat, Message, Trigger, TriggerInput, TriggerRun, TriggerStep, WidgetFilter } from "@/lib/types";
import { AUTO_HEAD, ChatReads, askReach, autoAnchor, autoLayout, autoLines, autoNodes, autoStates, type AutoState, CARD_RADIUS, GOAL_HEAD, LIVE_DEFAULT, NEEDS_MIN, READ_MIN, reviewPlaces, reviewReads, reviewWord, through, type ReviewKind, charsFor, chipWord, finishedStatus, goalLayout, goalLines, inSight, joinRows, levelOf, localDay, money, spendDays, spendToday, stateOf, subState, tailOf, toolWord, waitingSize, whenWord, widgetRows, widgetTitle, windowChat, windowOf, ripen, type CardState, type WidgetChat } from "@/lib/gridCards";
import { LOOK_RADIUS, lookOf, paletteOf, wearTheme, wornLook } from "@/lib/gridTheme";
import { reportError } from "@/lib/reportError";
import { reuseRows } from "@/lib/byId";
import { textOf } from "@/lib/grouping";
import { appActivity, onAppActivity } from "@/lib/appActivity";
import { drawChip, drawFace, drawWidgetFace, el, makeFace, makeWidgetFace, mark, type Act, type Ask, type Face, type WidgetFace, type WidgetWords } from "./cardFace";
import { threadIn } from "./CardThread";
import { STATUS_LABEL, cardOpen, weekLines, type GoalCard, type GoalDetail, type WeekSummary } from "@/lib/goals";
import { phoneStandalone } from "@/lib/remote/phone";
import { openGoals } from "@/components/Goals/openGoals";
import { zoneById } from "@/lib/zoneById";

type Layer = { el: HTMLDivElement; S: View };
interface Card extends Face {
  key: string;
  it: BoardChat;
  z: number;
  /** Close up: the chat itself, by its own message components (CardThread.tsx). Kept, unseen, while the view is further out. */
  thread: (ReturnType<typeof threadIn> & { el: HTMLDivElement }) | null;
  L: Layer | null;
  /** The view it was last laid out for, and where that put it. */
  S: View | null; px: number; py: number;
  /** -1 not laid out (far off screen), else what its width on screen shows (gridCards levelOf). */
  lv: -1 | 0 | 1 | 2;
  near: boolean;
  /** Screen size it was laid out at. */
  sw: number; sh: number;
  state: CardState;
  /** What its words were last drawn from, so the same again draws nothing. */
  drawn: string;
  at: number;
  want: boolean;
  wasWorking: boolean;
  /** The answer it watched being written, shown until the chat's saved end is read again. */
  last: string;
  /** Its real chat is showing over it: its own words are not drawn. */
  covered: boolean;
  /** Its chat's name when the list was last made. */
  named: string;
}
export interface Needing { key: string; chat: string; x: number; y: number; w: number; h: number }
/** Every card on the board with its state, for "N need you" and the phone's list. */
export interface CardRow extends Needing { state: CardState; title: string; word: string }
/** A card whose real chat is ready: the board puts the chat into `body`; a window's (`tab`), the tab it shows. */
export interface LiveCard { key: string; chat: string; tab?: string; body: HTMLDivElement }
/** A goal frame's own part over the board: its band (name, state, progress, spend), the goal's line and branches, the
 * sub-agents not started yet, and the end. Its cards are chat cards like any other, laid out from the goal. */
interface GoalEl { key: string; it: BoardGoal; z: number; el: HTMLDivElement; L: Layer | null; drawn: string }
type Box = { x: number; y: number; w: number; h: number };
/** An automation frame over the board (step 8): its band, its nodes and the arrows between them. `run` is the run it
 * shows (null: the latest), `edit` the node being changed on it. */
interface AutoEl { key: string; it: BoardAuto; z: number; el: HTMLDivElement; L: Layer | null; drawn: string; run: string | null; edit: string | null }
/** A review card (step 5): what waits for your yes, beside the chat card or goal frame it belongs to (`of`), at `x, y, w, h`
 * on the board. Nothing of it is stored; it goes when it is answered. Drawn (`on`) only near the view and big enough on screen
 * to read; its body then holds the chat's own buttons (put in by the board through a portal). */
interface Rev extends Box { ofAt: string; key: string; kind: ReviewKind; chat: string; goal: string; card: GoalCard | null; of: BoardItem & Box; n: number; el: HTMLDivElement; title: HTMLSpanElement; word: HTMLSpanElement; body: HTMLDivElement; L: Layer | null; on: boolean }
/** A review card big enough to answer on: the board puts the chat's own approval, question, review queue or goal card into `body`. */
export interface ReviewCard { key: string; kind: ReviewKind; chat: string; goal: string; card: GoalCard | null; body: HTMLDivElement }
/** A widget over the board (step 7): its kind and filter are the item's; what it lists is drawn from the app, by `drawn`.
 * `more`: its words, zone and project boxes are out; `asked`: when what it asks you last changed. */
interface WidgetEl extends WidgetFace { key: string; it: BoardWidget; z: number; bar: HTMLDivElement | null; more: boolean; L: Layer | null; lv: -1 | 0 | 1 | 2; sw: number; sh: number; drawn: string; asked: number }
interface Live { key: string; chat: string; tab?: string; el: HTMLDivElement; title: HTMLSpanElement; word: HTMLSpanElement; body: HTMLDivElement; lw: number; lh: number; shown: boolean; state: string; mounted: boolean; snap?: boolean }
/** A window over the board (step 7): still, its name and a picture of what it last showed; real, a Live over it. */
interface WinEl { key: string; it: BoardWindow; z: number; el: HTMLDivElement; title: HTMLSpanElement; sub: HTMLSpanElement; pic: HTMLDivElement; L: Layer | null; lv: -1 | 0 | 1; sw: number; sh: number; covered: boolean; drawn: string; shot: number }

/** Each window's picture, a still copy of what it last showed, for every board that shows it (this session): by tab and chat. */
const pictures = new Map<string, { el: HTMLElement; w: number; h: number; at: number }>();
const picKey = (w: { tab: string; chat?: string }) => `${w.tab}\n${w.chat ?? ""}`;
let picAt = 0;
/** A still copy of what `body` shows: no handlers (React's are on the root), its scroll places kept to put back once shown. */
function snapshot(body: HTMLElement, w: number, h: number) {
  const copy = body.cloneNode(true) as HTMLElement, from = [body, ...body.querySelectorAll<HTMLElement>("*")], to = [copy, ...copy.querySelectorAll<HTMLElement>("*")];
  from.forEach((e, i) => {
    const c = to[i];
    if (!c) return;
    if (e.scrollTop || e.scrollLeft) { c.dataset.st = String(e.scrollTop); c.dataset.sl = String(e.scrollLeft); }
    if (e instanceof HTMLInputElement || e instanceof HTMLTextAreaElement) c.setAttribute("value", e.value);
    if (e instanceof HTMLCanvasElement && e.width && e.height) { try { (c as HTMLCanvasElement).getContext("2d")?.drawImage(e, 0, 0); } catch { /* a tainted canvas stays blank */ } }
    c.removeAttribute("id");
  });
  return { el: copy, w: Math.max(1, Math.round(w)), h: Math.max(1, Math.round(h)), at: ++picAt };
}
/** A window card's mark (paths in a 16 px box), by what its tab is. */
const WINDOW_ICON: Record<string, string> = {
  terminals: '<path d="M2.5 3.5h11v9h-11z"/><path d="M5 6.5l2 1.5-2 1.5M8.5 10h2.5"/>',
  browser: '<circle cx="8" cy="8" r="5.8"/><path d="M2.2 8h11.6M8 2.2c1.7 1.6 2.5 3.5 2.5 5.8S9.7 12.2 8 13.8C6.3 12.2 5.5 10.3 5.5 8S6.3 3.8 8 2.2"/>',
  files: '<path d="M2.5 4.5V12a1 1 0 0 0 1 1h9a1 1 0 0 0 1-1V6a1 1 0 0 0-1-1H8L6.5 3.5h-3a1 1 0 0 0-1 1"/>',
  goal: '<path d="M3.5 14V2.5M3.5 3h8l-1.6 2.6L11.5 8.2h-8"/>',
  automations: '<path d="M9 1.8 3.5 9h4L7 14.2 12.5 7h-4z"/>',
  file: '<path d="M4 1.8h5l3 3v9.4H4z"/><path d="M9 1.8v3h3"/>',
  other: '<rect x="2.5" y="3" width="11" height="10" rx="1.5"/><path d="M2.5 6h11"/>',
};
const windowIcon = (tab: string): string => {
  const k = windowOf(tab);
  return k?.section === "terminals" || k?.section === "browser" || k?.section === "files" ? k.section : k?.kind === "goal" || k?.kind === "goals" ? "goal" : k?.kind === "automations" || k?.kind === "file" ? k.kind : "other";
};

const SETTLE_MS = 140;
/** How often what moves in the cards moves on (ChatCards.beat). */
const BEAT_MS = 125;
/** How many cards hold their chat's own messages at once. More than this in sight at reading size (a 4K screen of small cards):
 * the rest show their name, state and last words until there is room. */
const MAX_THREADS = 40;
/** How often a second the writing chats close up are drawn, all of them together: past four at once they take turns, so eight cost what four do. */
const THREAD_DRAWS = 16;
/** How often a writing chat close up is drawn while it is just out of sight, so a pan finds it nearly up to date. */
const UNSEEN_MS = 2000;
/** The least time between two cards drawn at rest: a frame each, on any screen. Chats close up are spread out evenly, so what moves goes with them. */
const DRAW_GAP_MS = 12, THREAD_GAP_MS = 1000 / THREAD_DRAWS;
const RUN = [{ transform: "translateX(-100%)" }, { transform: "translateX(250%)" }], SPIN = [{ transform: "rotate(0deg)" }, { transform: "rotate(360deg)" }];
/** How bright one of the three dots is at `p` turns: up and down in the first 60%, then dim. */
const dotGlow = (p: number) => { const x = p - Math.floor(p); return x < 0.3 ? 0.35 + (0.65 * x) / 0.3 : x < 0.6 ? 1 - (0.65 * (x - 0.3)) / 0.3 : 0.35; };
const SEEN_KEY = "multizone.grid.seen";
let seen: Record<string, number> | null = null;
const seenOf = (): Record<string, number> => { if (!seen) { try { seen = JSON.parse(localStorage.getItem(SEEN_KEY) ?? "{}") ?? {}; } catch { seen = {}; } } return seen!; };
const saveSeen = () => { try { localStorage.setItem(SEEN_KEY, JSON.stringify(seenOf())); } catch { /* private window */ } };
/** Chats that finished while a card watched and haven't been used since (this session). */
const fresh = new Set<string>();
/** Marks the chat used: its card is no longer "done · new". */
export function markSeen(chat: string) {
  fresh.delete(chat);
  const c = useApp.getState().chats.find((x) => x.id === chat);
  if (c) { seenOf()[chat] = c.updatedAt; saveSeen(); }
}

/** The boards that show chat cards: told when something read for a chat came (or is worth asking for again). */
const readWatch = new Set<(chat: string) => void>();
const told = (chat: string) => readWatch.forEach((f) => f(chat));

/** Each chat's end as cards show it further out, read once for every board that shows it and again when the chat moves on. */
const TAIL_CHARS = 4000;
const tails = new ChatReads<api.ChatTail>(200, (chat) => api.getChatTail(chat, TAIL_CHARS), told);

/** The newest messages of each chat a card shows close up, the same way: a few more chats than cards that hold them (MAX_THREADS). */
const NEWEST = 60;
const newest = new ChatReads<Message[]>(48, async (chat, was) => {
  const some = await api.newestMessages(chat, NEWEST);
  // One long turn can be more messages than that: then all of them, so its steps are counted from the first.
  const l = some.length < NEWEST || some.some((m) => m.role === "user") ? some : await api.getMessages(chat), s = useApp.getState();
  if (l.some((m) => m.toolCalls) && !s.turnChangesByChat[chat] && canRead(chat)) void s.loadCheckpoints(chat).catch(() => {}); // the files a turn changed are listed under it
  return reuseRows(was ?? [], l);
}, told);
/** Those rows with what the window heard since, made again only when either changed. */
const joined = new WeakMap<Message[], { live?: Message[]; out: Message[] }>();
function rowsFor(chat: string, updatedAt: number): Message[] | null {
  const read = newest.get(chat, updatedAt), live = useApp.getState().messagesByChat[chat];
  if (!read) return null;
  let j = joined.get(read);
  if (!j || j.live !== live) joined.set(read, (j = { live, out: joinRows(read, live) }));
  return j.out;
}
/** Nothing of a chat stays here once it is locked or deleted, whether or not a board is open. */
const canRead = (chat: string) => { const { chats } = useApp.getState(); return chats.some((c) => c.id === chat) && !isLockedNow(chats, chat, useChatLocks.getState().unlocked); };
const forget = () => { tails.keep(canRead); newest.keep(canRead); };
useApp.subscribe((s, p) => { if (s.chats !== p.chats) forget(); });
useChatLocks.subscribe(forget);

/** How many changes each chat has staged for review (review mode), read once for every board and again when its turn ends. */
const staged = new Map<string, { n: number; asked: boolean }>();
const stagedWatch = new Set<() => void>();
function stagedOf(chat: string): number {
  const e = staged.get(chat);
  if (e) return e.n;
  staged.set(chat, { n: 0, asked: true });
  api.listStagedEdits(chat).then((l) => { staged.set(chat, { n: l.length, asked: false }); if (l.length) stagedWatch.forEach((f) => f()); }, () => staged.set(chat, { n: 0, asked: false }));
  return 0;
}
/** What waits for a yes in chat `chat` but a question: its tool approvals and its changes staged for review. */
const yesOf = (chat: string) => (chat ? (useApp.getState().pendingApprovalByChat[chat]?.length ?? 0) + stagedOf(chat) : 0);
/** Read chat `chat`'s staged changes again (its turn ended, or its review card was answered). */
export function restage(chat: string) {
  const was = staged.get(chat)?.n ?? 0;
  staged.delete(chat);
  api.listStagedEdits(chat).then((l) => { staged.set(chat, { n: l.length, asked: false }); if (l.length !== was) stagedWatch.forEach((f) => f()); }, () => {});
}

// ── Goals on boards (step 3): each goal's detail, read once for every board that shows it and again when it changes ──
const goals = new Map<string, { g: GoalDetail | null; gone: boolean; failed?: boolean; asked: boolean }>();
const goalWatch = new Set<() => void>();
/** Goes up whenever a goal shown on a board changes: the frames' cards are laid out again. */
let goalVer = 0;
let goalOff: Promise<() => void> | null = null;
const goalSoon = new Map<string, number>();
function readGoal(id: string) {
  const e = goals.get(id) ?? { g: null, gone: false, asked: false };
  goals.set(id, e);
  if (e.asked) return;
  e.asked = true;
  api.getGoal(id).then((g) => { goals.set(id, { g, gone: false, asked: false }); }, (x) => {
    const gone = isNotFound(x);
    goals.set(id, { g: gone ? null : e.g, gone, failed: !gone && !e.g, asked: false });
    // Couldn't read it: try again by itself, or, with no board open, when one next shows it.
    if (!gone && !goalSoon.has(id)) goalSoon.set(id, window.setTimeout(() => { goalSoon.delete(id); if (goalWatch.size) readGoal(id); else goals.delete(id); }, 4000));
  })
    .finally(() => { goalVer++; goalWatch.forEach((f) => f()); });
}
/** Goal `id` as last read (null while it is first read, or if it is gone); reads it if it hasn't been. */
function goalFor(id: string): { g: GoalDetail | null; gone: boolean; failed?: boolean } {
  goalOff ??= api.onGoalsChanged((e) => {
    if (!goals.has(e.id) || goalSoon.has(e.id)) return;
    goalSoon.set(e.id, window.setTimeout(() => { goalSoon.delete(e.id); readGoal(e.id); }, 150)); // a burst of changes reads it once
  });
  const e = goals.get(id);
  if (!e) readGoal(id);
  return e ?? { g: null, gone: false };
}

// ── The week's goal numbers on boards: read once for every widget that shows them, again when a goal changes ──
const weeks = new Map<string, { s: WeekSummary | null; asked: boolean }>();
const weekWatch = new Set<() => void>();
let weekOff: Promise<() => void> | null = null, weekSoon = 0;
function readWeek(goal: string) {
  const e = weeks.get(goal) ?? { s: null, asked: false };
  weeks.set(goal, e);
  if (e.asked) return;
  e.asked = true;
  api.goalsWeek(undefined, goal || undefined).then((s) => { weeks.set(goal, { s, asked: false }); }, () => { weeks.set(goal, { s: e.s, asked: false }); }).finally(() => weekWatch.forEach((f) => f()));
}
function weekFor(goal: string): WeekSummary | null {
  weekOff ??= api.onGoalsChanged(() => { window.clearTimeout(weekSoon); weekSoon = window.setTimeout(() => [...weeks.keys()].forEach(readWeek), 300); });
  if (!weeks.has(goal)) readWeek(goal);
  return weeks.get(goal)?.s ?? null;
}

// ── Automations on boards (step 8): every automation, read once for all boards, and each shown one's last runs ──
const autos: { list: Trigger[] | null; runs: Map<string, TriggerRun[]> } = { list: null, runs: new Map() };
export const autoWatch = new Set<() => void>();
/** Goes up whenever an automation shown on a board (or one of its runs) changes: the frames are drawn again. */
let autoVer = 0;
let autoOff: Promise<() => void> | null = null, autoSoon = 0;
export function readAutos(ids: string[]) {
  void Promise.all([api.listTriggers().then((l) => { autos.list = l; }), ...ids.map((id) => api.listTriggerRuns({ triggerId: id, limit: 8 }).then((r) => { autos.runs.set(id, r); }))])
    .catch(() => {}).finally(() => { autoVer++; autoWatch.forEach((f) => f()); });
}
/** Automation `id` as last read (null while it is first read, or if it is gone), with its last runs, newest first. */
export function autoFor(id: string): { t: Trigger | null; gone: boolean; runs: TriggerRun[] } {
  autoOff ??= api.onTriggersChanged(() => { window.clearTimeout(autoSoon); autoSoon = window.setTimeout(() => readAutos([...autos.runs.keys()]), 150); }); // a burst of changes reads once
  if (!autos.runs.has(id)) { autos.runs.set(id, []); readAutos([id]); }
  const t = autos.list?.find((x) => x.id === id) ?? null;
  return { t, gone: !!autos.list && !t, runs: autos.runs.get(id) ?? [] };
}
/** The automation as a write to it: the same, so a change on the board changes only what it names. */
export const inputOf = (t: Trigger): TriggerInput => ({ id: t.id, name: t.name, kind: t.kind, zoneId: t.zoneId, projectId: t.projectId, prompt: t.prompt, config: t.config, steps: t.steps, enabled: t.enabled,
  maxPerHour: t.maxPerHour, retries: t.retries, backoffSeconds: t.backoffSeconds, dailyCapUsd: t.dailyCapUsd, carryOn: t.carryOn, catchUp: t.catchUp });
/** A node's state as a card's colour: working, finished, failed, or waiting for you. */
const AUTO_TONE: Record<AutoState, CardState> = { idle: "idle", working: "working", done: "finished", skipped: "finished", failed: "failed", waiting: "needs" };
/** A node's state on its chip, and each kind's mark: what sets it off, a run, a tick to wait for, an "only if". */
const NODE_WORD: Partial<Record<AutoState, string>> = { working: "Working", done: "Done", skipped: "Skipped", failed: "Failed", waiting: "Asks you" };
const NODE_ICON: Record<string, string> = {
  on: '<path d="M8 1.8v5.4M4.4 4.2a5.4 5.4 0 1 0 7.2 0"/>', run: '<path d="M8 2l1.4 4.1L13.5 8l-4.1 1.4L8 13.5l-1.4-4.1L2.5 8l4.1-1.9z"/>',
  ok: '<circle cx="8" cy="8" r="5.8"/><path d="M5.4 8.2l1.8 1.8 3.4-3.8"/>', if: '<path d="M8 2v4M8 6 4 10v4M8 6l4 4v4"/>',
};
export const RUN_WORD: Record<string, string> = { running: "Running", waiting: "Waiting for you", done: "Done", failed: "Failed", rejected: "Turned down", skipped: "Skipped", stopped: "Stopped" };

// ── Today's spend (step 7), read once for every board that shows it and again a moment after a chat stops writing ──
type Spend = ReturnType<typeof spendToday> & { days: number[] };
let spend: { day: string; v: Spend | null; asked: boolean; stale: boolean } | null = null;
const spendWatch = new Set<() => void>();
function spendNow(): Spend | null {
  const day = localDay();
  if (spend && spend.day === day && (!spend.stale || spend.asked)) return spend.v;
  // shortcut: the day turns over only when something else redraws the widget after midnight; add a timer if that matters
  const was = spend?.v ?? null;
  spend = { day, v: was, asked: true, stale: false };
  api.usageHistory(7).then((h) => { spend = { day, v: { ...spendToday(h.daily, day), days: spendDays(h.daily, new Date()) }, asked: false, stale: false }; spendWatch.forEach((f) => f()); }, () => { if (spend) spend.asked = false; });
  return was;
}
let spendSoon = 0;
/** A chat stopped writing: what it spent is in the history a moment later. */
function spendStale() { window.clearTimeout(spendSoon); spendSoon = window.setTimeout(() => { if (spend) { spend.stale = true; spendWatch.forEach((f) => f()); } }, 1500); }

const COARSE = window.matchMedia("(pointer: coarse)");
/** The smallest letters of a frame's title, in screen px: 12 by touch (as the cards' own words, styles.css). */
const smallest = () => (COARSE.matches ? 12 : 11);
const OPEN_ICON = mark('<path d="M6 3h7v7M13 3 4 12"/>');
const same = (a: View | null, b: View | null) => !!a && !!b && a.x === b.x && a.y === b.y && a.z === b.z;

/** Whether something from `t` up to `stop` would scroll by `dy` (so the wheel is its, not the board's). */
function scrolls(t: EventTarget | null, stop: HTMLElement, dy: number): boolean {
  for (let n = t instanceof HTMLElement ? t : null; n && n !== stop; n = n.parentElement) {
    if (n.scrollHeight <= n.clientHeight + 1 || !/auto|scroll/.test(getComputedStyle(n).overflowY)) continue;
    if (dy > 0 ? n.scrollTop + n.clientHeight < n.scrollHeight - 1 : n.scrollTop > 0) return true;
  }
  return false;
}

/** A short line saying what an approval would do: the tool and its first plain argument. */
function approvalLine(name: string, args: string): string {
  let what = "";
  try { const v = JSON.parse(args) as Record<string, unknown>; what = String(Object.values(v).find((x) => typeof x === "string" && x.trim()) ?? ""); } catch { /* not JSON yet */ }
  what = what.replace(/\s+/g, " ").trim();
  return `Wants to ${toolWord(name)}${what ? `: ${what.length > 140 ? what.slice(0, 139) + "…" : what}` : ""}`;
}

export class ChatCards {
  private L: Layer | null = null;
  private cards = new Map<string, Card>();
  private items: BoardItem[] | null = null;
  private V: View | null = null;
  private W = 0; private H = 0;
  private moved = -1e9;
  private todo: Card[] = [];
  private dirty = new Set<Card>();
  private raf = 0; private timer = 0;
  private asleep = false;
  private listN = -1;
  private badges: HTMLDivElement[] = [];
  private unsub: Array<() => void> = [];
  /** For the test scripts: frames that changed a card, and how many new-words updates there were. */
  private probe = ((window as unknown as { __grid?: { changed: boolean; updates: number; layouts: number } }).__grid ??= { changed: false, updates: 0, layouts: 0 });

  private live: Live[] = []; // most recently used first
  private entered: Live | null = null;
  private liveHost: HTMLDivElement | null = null;
  private held = new Map<string, Box>();
  private liveMoved = false;
  private soon: string | null = null;
  private pinch: { d: number; cx: number; cy: number } | null = null;
  private away = phoneStandalone(); // a phone on its own: a chat it doesn't have is on the computer, not deleted
  private goalEls = new Map<string, GoalEl>();
  private autoEls = new Map<string, AutoEl>();
  private autoHeld = false;
  private onAuto = () => { for (const a of this.autoEls.values()) a.drawn = ""; if (this.autoEls.size) this.placeAutos(); };
  private expanded = new WeakMap<BoardItem[], { v: number; out: BoardItem[] }>();
  private subs = new WeakMap<BoardGoal, { v: number; cards: BoardChat[] }>();
  private onGoal = () => { this.opts.redraw?.(); if (this.widgets.size) { this.wDirty = true; this.kick(); } if (this.wins.size) this.winsChanged(); };
  private widgets = new Map<string, WidgetEl>();
  /** The store moved on in a way a widget shows since the widgets were last drawn; drawn at most `gridCardUpdatesPerSecond`. */
  private wDirty = false; private wAt = -1e9;
  private wSeen: unknown[] = [];
  private wStreaming = new Set<string>();
  private wins = new Map<string, WinEl>();
  private winHeld = false;
  private winSeen: unknown[] = [];
  /** A window being drawn once, out of sight, for its first picture (one at a time, in a free real place). */
  private camera: { l: Live; timer: number } | null = null;

  constructor(private host: HTMLDivElement, private opts: {
    open: (chat: string) => void;
    needs?: (cards: CardRow[]) => void;
    /** The cards whose real chat is ready, most recent first: the board renders a chat into each body. */
    live?: (cards: LiveCard[]) => void;
    /** The card you were in went (too small, off the board, closed): the board takes the keys back. */
    left?: () => void;
    /** A card that was asked for with `enterSoon` is on the board now. */
    into?: (key: string) => void;
    /** Two fingers on the chat you are in move the board: from screen point (cx0, cy0) to (cx, cy), zoomed by k. */
    pinch?: (cx0: number, cy0: number, cx: number, cy: number, k: number, start: boolean) => void;
    /** Ctrl and the wheel (or a trackpad pinch) over the chat you are in zoom the board, not the page. */
    wheel?: (e: WheelEvent) => void;
    /** A goal on the board changed: draw the board again (its frames' cards are laid out anew through `expand`). */
    redraw?: () => void;
    /** The review cards big enough to answer on: the board renders the chat's own buttons into each body. */
    reviews?: (cards: ReviewCard[]) => void;
    /** A goal's "ready for your look" was pressed: bring box `b` (board units, its review card) up to reading size. */
    look?: (b: Box) => void;
    /** A widget's filter was changed on it: the board saves `filter` into item `it`. */
    widget?: (it: BoardWidget, filter: WidgetFilter) => void;
    /** A node of automation frame `it` was moved to `at` (board units from the frame's corner): the board saves it into `it.np`. */
    autoMove?: (it: BoardAuto, key: string, at: [number, number], af: [number, number]) => void;
    /** A window's "open beside the board": its tab in a pane (a workspace section about chat `chat`). */
    openTab?: (tab: string, chat: string) => void;
  }) {
    goalWatch.add(this.onGoal);
    this.unsub.push(() => goalWatch.delete(this.onGoal));
    const onWeek = () => { if (this.widgets.size) { this.wDirty = true; this.kick(); } };
    weekWatch.add(onWeek);
    this.unsub.push(() => weekWatch.delete(onWeek));
    autoWatch.add(this.onAuto);
    this.unsub.push(() => autoWatch.delete(this.onAuto));
    const onSpend = () => { if (this.widgets.size) { this.wDirty = true; this.kick(); } };
    spendWatch.add(onSpend);
    this.unsub.push(() => spendWatch.delete(onSpend));
    const press = (ev: Event) => { this.down = ev.type === "pointerdown"; if (!this.down && this.revWait) release(); };
    const release = () => { if (!this.revWait) return; this.revWait = false; this.revSig = ""; this.changed(); };
    window.addEventListener("pointerdown", press, true); window.addEventListener("pointerup", press, true); window.addEventListener("pointercancel", press, true); window.addEventListener("focusout", release, true);
    this.unsub.push(() => { for (const t of ["pointerdown", "pointerup", "pointercancel"]) window.removeEventListener(t, press, true); window.removeEventListener("focusout", release, true); });
    const onStaged = () => { this.revSig = ""; this.changed(); };
    stagedWatch.add(onStaged);
    this.unsub.push(() => stagedWatch.delete(onStaged));
    const onRows = (chat: string) => { for (const c of this.cards.values()) if (c.it.chat === chat) { c.want = true; this.dirty.add(c); } this.kick(); };
    readWatch.add(onRows);
    this.unsub.push(() => readWatch.delete(onRows));
    const wear = (t: ThemePrefs) => wearTheme(paletteOf(t), lookOf(t.gridCards));
    wear(useApp.getState().theme);
    this.unsub.push(useApp.subscribe((s, p) => { if (s.theme === p.theme) return; wear(s.theme); if (lookOf(s.theme.gridCards) !== lookOf(p.theme.gridCards)) this.relook(); }));
    this.unsub.push(useApp.subscribe((s, p) => {
      if (s.streamingByChat !== p.streamingByChat || s.pendingApprovalByChat !== p.pendingApprovalByChat || s.questionsByChat !== p.questionsByChat || s.chats !== p.chats) this.changed();
      if (s.activeChatId !== p.activeChatId && s.activeChatId && this.has(s.activeChatId)) { markSeen(s.activeChatId); this.changed(); }
    }));
    this.unsub.push(useChatLocks.subscribe(() => this.changed()));
    this.unsub.push(onAppActivity((a) => { if (!a.hidden) this.kick(); }));
    this.unsub.push(useApp.subscribe((s, p) => { if (this.widgets.size && (s.zones !== p.zones || s.projects !== p.projects)) { this.wDirty = true; this.kick(); } }));
  }

  /** The look of the cards that are not chats changed (ThemePrefs.gridCards): each is drawn anew, and the board under them. */
  private relook() {
    for (const x of [...this.goalEls.values(), ...this.autoEls.values(), ...this.widgets.values(), ...this.wins.values()]) x.drawn = "";
    this.placeFrames();
    for (const w of this.widgets.values()) if (w.lv >= 0) this.drawWidget(w);
    for (const w of this.wins.values()) if (w.lv >= 0) this.drawWin(w);
    for (const l of this.live) l.lw = 0; // its corners
    this.placeLive(true);
    this.opts.redraw?.();
  }

  /**
   * The items with each goal frame's cards after it (its lead and the sub-agents that have a chat), laid out from the goal:
   * what the cards, the ink above them and a tap on the board go by. The same list back while nothing of it changed.
   */
  expand(items: BoardItem[]): BoardItem[] {
    const m = this.expanded.get(items);
    if (m && m.v === goalVer) return m.out;
    let out = items;
    if (items.some((it) => it.t === "goal")) {
      out = [];
      for (const it of items) { out.push(it); if (it.t === "goal") out.push(...this.subsOf(it)); }
    }
    this.expanded.set(items, { v: goalVer, out });
    return out;
  }

  private subsOf(f: BoardGoal & { pg?: string }): BoardChat[] {
    const m = this.subs.get(f);
    if (m && m.v === goalVer) return m.cards;
    const { g } = goalFor(f.goal), cards: BoardChat[] = [];
    if (g && !this.away) {
      const s = goalLayout(f, g), pg = f.pg ? { pg: f.pg } : {};
      if (s.lead && g.leadChatId) cards.push({ t: "chat", chat: g.leadChatId, ...s.lead, ...pg, sub: { of: f, goal: f.goal, spent: g.leadSpentUsd ?? 0 } });
      for (const t of s.slots) if (t.chat) cards.push({ t: "chat", chat: t.chat, x: t.x, y: t.y, w: t.w, h: t.h, ...pg, sub: { of: f, goal: f.goal, item: t.id, status: t.status, title: t.title, attempts: t.attempts, spent: t.spent, note: t.note } });
    }
    this.subs.set(f, { v: goalVer, cards });
    return cards;
  }

  private has(chat: string) { for (const c of this.cards.values()) if (c.it.chat === chat) return true; return false; }

  /** Called with every board frame: the page's items and the view. Cheap when nothing of the cards changed. */
  sync(items: BoardItem[], v: View, W: number, H: number, where?: (it: BoardItem) => BoardItem) {
    if (this.asleep) return;
    if (W !== this.W || H !== this.H) { this.W = W; this.H = H; this.moved = performance.now(); this.kick(); }
    if (!this.L && items !== this.items && items.some((it) => it.t === "goal" || it.t === "widget" || it.t === "window" || it.t === "auto")) { this.V = { ...v }; this.L = this.layer(v); } // a frame to lay out before any card
    if (items !== this.items) this.setItems(items);
    if (!this.cards.size && !this.goalEls.size && !this.widgets.size && !this.wins.size && !this.autoEls.size) return;
    if (!same(this.V, v)) {
      this.V = { ...v };
      this.moved = performance.now();
      if (!this.L) this.L = this.layer(v);
      this.slide();
      this.kick();
    }
    if (this.held.size) this.held.clear();
    if (where) for (const c of this.cards.values()) { // in the hand: it follows now, not after the move
      const to = where(c.it) as BoardChat;
      if (to !== c.it && (to.x !== c.it.x || to.y !== c.it.y || to.w !== c.it.w || to.h !== c.it.h)) { this.place({ ...c, it: to } as Card, c); this.held.set(c.key, to); }
    }
    if (this.goalEls.size && (where || this.goalHeld)) { this.goalHeld = !!where; this.placeGoals(where); }
    if (this.autoEls.size && (where || this.autoHeld)) { this.autoHeld = !!where; this.placeAutos(where); }
    if (this.revs.size && (where || this.revHeld)) { this.revHeld = !!where; this.placeReviews(where); }
    if (this.widgets.size && (where || this.wHeld)) { this.wHeld = !!where; this.placeWidgets(where); }
    if (this.wins.size && (where || this.winHeld)) {
      this.winHeld = !!where; this.placeWins(where);
      if (where) for (const w of this.wins.values()) { const to = where(w.it); if (to !== w.it) this.held.set(w.key, to as BoardWindow); } // a real one in the hand follows it
    }
    if (this.live.length) this.placeLive(false);
  }

  /** Behind another tab: nothing is drawn or updated until it is back. */
  sleep(on: boolean) {
    this.asleep = on;
    if (on) { cancelAnimationFrame(this.raf); window.clearTimeout(this.timer); this.raf = this.timer = 0; this.hush(); this.stopCamera(); }
    else { for (const c of this.cards.values()) c.want = true; this.V = null; }
  }

  destroy() {
    this.unsub.forEach((u) => u());
    this.goalEls.clear();
    this.autoEls.clear();
    this.widgets.clear();
    this.stopCamera();
    this.wins.clear();
    this.revs.clear();
    this.live = []; this.entered = null;
    cancelAnimationFrame(this.raf); window.clearTimeout(this.timer); this.hush();
    for (const c of this.cards.values()) this.dropThread(c);
    this.host.replaceChildren();
    this.cards.clear();
  }

  /** The card of chat item `it`, for "N need you" to bring into view and hand the keyboard to: its review card's first button. */
  focus(key: string) {
    const c = this.cards.get(key), r = c && [...this.revs.values()].find((x) => x.chat === c.it.chat);
    ((r?.on ? r.body.querySelector("button") ?? r.el.querySelector("button") : null) ?? c?.el.querySelector("button"))?.focus({ preventScroll: true });
  }
  /** Each review card's box as a board item (a frame's shape), those drawn at zoom `z`: what "fit everything" takes in too. */
  reviewItems(z = Infinity): BoardItem[] { return [...this.revs.values()].filter((r) => reviewReads(r, z)).map((r) => ({ t: "frame", x: r.x, y: r.y, w: r.w, h: r.h })); }
  /** Card `key` with its review cards beside it (board units), or the first of those: what "N need you" brings into view. */
  reach(key: string): Box | null {
    const c = this.cards.get(key);
    return c ? askReach(c.it, [...this.revs.values()].filter((r) => r.chat === c.it.chat), this.W, this.H) : null;
  }
  /** The waiting card drawn at screen point (x, y), where it is bigger than its place on the board. */
  waitingAt(x: number, y: number): BoardChat | undefined {
    const V = this.V;
    return V ? [...this.cards.values()].find((c) => c.state === "needs" && c.S && c.lv !== -1 && Math.abs(V.x + (c.it.x + c.it.w / 2) * V.z - x) * 2 < (c.sw * V.z) / c.S.z && Math.abs(V.y + (c.it.y + c.it.h / 2) * V.z - y) * 2 < (c.sh * V.z) / c.S.z)?.it : undefined;
  }

  private setItems(items: BoardItem[]) {
    this.items = items;
    const nth = new Map<string, number>(), keep = new Set<string>(), fresh: string[] = [];
    let moved = 0;
    const keepG = new Set<string>(), keepW = new Set<string>(), keepN = new Set<string>(), keepA = new Set<string>();
    items.forEach((it, z) => {
      if (it.t === "auto") {
        const n = nth.get("a:" + it.trigger) ?? 0; nth.set("a:" + it.trigger, n + 1);
        const key = `a:${it.trigger}|${n}`;
        keepA.add(key);
        const ae = this.autoEls.get(key) ?? { key, it, z, el: el("div", "mz-goal mz-auto"), L: null, drawn: "", run: null, edit: null };
        if (ae.it !== it) { ae.it = it; ae.drawn = ""; }
        ae.z = z; ae.el.style.zIndex = String(z);
        this.autoEls.set(key, ae);
        return;
      }
      if (it.t === "window") {
        const id = `n:${picKey(it)}`, n = nth.get(id) ?? 0; nth.set(id, n + 1);
        const key = `${id}|${n}`;
        keepN.add(key);
        const w = this.wins.get(key) ?? this.makeWin(key, it, z);
        if (w.it !== it) { const geo = w.it.x !== it.x || w.it.y !== it.y || w.it.w !== it.w || w.it.h !== it.h; w.it = it; if (geo) w.drawn = ""; }
        if (w.z !== z) { w.z = z; w.el.style.zIndex = String(z); }
        this.wins.set(key, w);
        keep.add(key); // a real window over it stays
        return;
      }
      if (it.t === "widget") {
        const key = `w|${keepW.size}`;
        keepW.add(key);
        if (!this.widgets.size) this.askedBefore();
        const w = this.widgets.get(key) ?? this.makeWidget(key, it, z);
        if (w.it !== it) { w.it = it; w.drawn = ""; this.wDirty = true; this.wAt = -1e9; } // its filter changed: shown at once
        if (w.z !== z) { w.z = z; w.el.style.zIndex = String(z); }
        this.widgets.set(key, w);
        return;
      }
      if (it.t === "goal") {
        const n = nth.get("g:" + it.goal) ?? 0; nth.set("g:" + it.goal, n + 1);
        const key = `g:${it.goal}|${n}`;
        keepG.add(key);
        const ge = this.goalEls.get(key) ?? { key, it, z, el: el("div", "mz-goal"), L: null, drawn: "" };
        if (ge.it !== it) { ge.it = it; ge.drawn = ""; }
        ge.z = z; ge.el.style.zIndex = String(z);
        this.goalEls.set(key, ge);
        return;
      }
      if (it.t !== "chat") return;
      const n = nth.get(it.chat) ?? 0; nth.set(it.chat, n + 1);
      const key = `${it.chat}|${n}`;
      keep.add(key);
      const c = this.cards.get(key);
      if (!c) {
        const nc = this.make(key, it, z); this.cards.set(key, nc); this.todo.push(nc); if (it.chat) fresh.push(it.chat);
        if (this.soon && it.chat === this.soon) { this.soon = null; queueMicrotask(() => this.opts.into?.(key)); }
        return;
      }
      const geo = c.it.x !== it.x || c.it.y !== it.y || c.it.w !== it.w || c.it.h !== it.h;
      c.it = it;
      if (c.z !== z) { c.z = z; c.el.style.zIndex = String(z); }
      if (geo) { if (++moved <= 3 && this.L) this.place(c); else if (!this.todo.includes(c)) this.todo.push(c); }
    });
    for (const [k, c] of this.cards) if (!keep.has(k)) { this.dropThread(c); c.el.remove(); this.cards.delete(k); this.dirty.delete(c); }
    for (const [k, g] of this.goalEls) if (!keepG.has(k)) { g.el.remove(); this.goalEls.delete(k); }
    for (const [k, a] of this.autoEls) if (!keepA.has(k)) { a.el.remove(); this.autoEls.delete(k); }
    for (const [k, w] of this.widgets) if (!keepW.has(k)) { w.el.remove(); this.widgets.delete(k); }
    for (const [k, w] of this.wins) if (!keepN.has(k)) { w.el.remove(); this.wins.delete(k); if (this.camera?.l.key === k) this.stopCamera(); }
    if (this.goalEls.size) this.placeGoals();
    if (this.autoEls.size) this.placeAutos();
    if (this.widgets.size) this.placeWidgets();
    if (this.wins.size) { this.placeWins(); this.wantRipe = true; }
    if (this.live.some((l) => !keep.has(l.key))) { for (const l of this.live.filter((l) => !keep.has(l.key))) this.dropLive(l); this.emitLive(); }
    if (this.live.length) this.liveMoved = true;
    this.todo = this.todo.filter((c) => this.cards.get(c.key) === c);
    if (fresh.length) this.askedBefore(fresh);
    if (moved || this.cards.size !== this.listN) this.spread();
    this.revSig = ""; // whatever moved may lie where a review card was
    this.listN = -1; // moved, added or taken off: the list is made again
    this.changed();
    this.kick();
  }

  /** A question asked before this window loaded arrives as no event: read it back once for the new cards' chats, or for every chat a widget lists. */
  private askedBefore(chats?: string[]) {
    void api.pendingQuestions().then((list) => {
      const cur = useApp.getState().questionsByChat, add: typeof cur = {};
      for (const q of list) if ((!chats || chats.includes(q.chatId)) && !cur[q.chatId]?.some((x) => x.id === q.id)) (add[q.chatId] ??= [...(cur[q.chatId] ?? [])]).push(q);
      if (Object.keys(add).length) useApp.setState({ questionsByChat: { ...cur, ...add } });
    }).catch(() => {});
  }

  private make(key: string, it: BoardChat, z: number): Card {
    const f = makeFace(), e = f.el, open = el("button", "mz-gc-open");
    e.style.zIndex = String(z);
    open.type = "button"; open.title = "Open this chat"; open.setAttribute("aria-label", "Open this chat");
    open.innerHTML = OPEN_ICON;
    open.addEventListener("click", (ev) => { ev.stopPropagation(); if (it.chat) { markSeen(c.it.chat); this.opts.open(c.it.chat); } });
    f.head.append(open);
    const c: Card = { ...f, key, it, z, thread: null, L: null, S: null, px: 0, py: 0, lv: -1, near: false, sw: 0, sh: 0, state: "idle", drawn: "", at: 0, want: true, wasWorking: false, last: "", covered: false, named: "" };
    e.dataset.chat = it.chat ? "1" : "";
    this.tone(c); // its colours from the start: a card that stays idle never changes state
    return c;
  }

  /** The one element all of it lies in, laid out for view S. */
  private layer(S: View): Layer {
    const e = el("div", "mz-gc-layer");
    this.host.append(e);
    return { el: e, S: { ...S } };
  }

  /** The layer slides and scales as a picture of the view it was laid out for. */
  private slide() {
    const V = this.V!, l = this.L!, { x, y, k } = through(l.S, V);
    l.el.style.transform = same(l.S, V) ? "" : `translate(${x}px,${y}px) scale(${k})`;
  }

  /**
   * The layer is for the view as it is now, at a new zoom. Each card stays the picture it was, scaled on its own, until its turn
   * to be laid out comes. (A new layer for each zoom had every card moved into it, and an element that is moved is styled and
   * laid out from nothing, with the whole chat in it.)
   */
  private rezoom() {
    const V = this.V!, l = this.L!;
    l.S = { ...V };
    this.slide();
    for (const c of this.cards.values()) if (c.S && c.lv !== -1) {
      const { x, y, k } = through(c.S, V);
      c.el.style.transform = `translate(${x + c.px * k}px,${y + c.py * k}px) scale(${k})`;
    }
  }

  /** Where item `it` is on screen in view S, and whether it is in sight or near it (half a screen round), ready for a pan. */
  private box(it: Box, S: View) {
    const V = this.V ?? S; // where it is on screen now (the layer may be slid)
    return { sx: S.x + it.x * S.z, sy: S.y + it.y * S.z, sw: it.w * S.z, sh: it.h * S.z, seen: inSight(it, V, this.W, this.H), near: inSight(it, V, this.W, this.H, 0.5) };
  }

  /** The view a glide is on its way to, and what was laid out for it before it came into sight. */
  private aim: View | null = null;
  private early = new Set<HTMLElement>();
  /** The view is on its way to `to`: what will be in sight there and isn't laid out yet is laid out now, for its size there, and
   * scales as a picture until the view gets there. What is laid out already stays the picture it was. */
  ahead(to: View) {
    if (this.asleep || !this.L || same(this.V, to)) return;
    this.aim = { ...to }; this.moved = performance.now(); // on its way from now, though the view moves with the next frame
    const mid = (c: Card) => Math.hypot(to.x + (c.it.x + c.it.w / 2) * to.z - this.W / 2, to.y + (c.it.y + c.it.h / 2) * to.z - this.H / 2);
    this.todo = [...this.cards.values()].filter((c) => c.lv === -1 && inSight(c.it, to, this.W, this.H)).sort((a, b) => mid(a) - mid(b));
    if (this.todo.length) this.place(this.todo.shift()!); // the one it goes to: it may be in sight in the very next frame
    this.placeFrames();
    this.kick();
  }
  /** Where `e` of item `it` goes in the layer: its box in the view it is laid out for (the layer's, or for something `hidden` that a
   * glide will bring into sight, the glide's end), and what puts it at (x, y) of that view. */
  private spot(e: HTMLElement, it: Box, hidden: boolean) {
    const L = this.L!.S, to = this.aim, early = !!to && (this.early.has(e) || (hidden && inSight(it, to, this.W, this.H)));
    if (early) this.early.add(e);
    const S = early && to.z !== L.z ? to : L, p = through(S, L), b = this.box(it, S);
    return { ...b, S, near: b.near || early, at: (x: number, y: number) => (S === L ? `translate(${Math.round(x)}px,${Math.round(y)}px)` : `translate(${p.x + x * p.k}px,${p.y + y * p.k}px) scale(${p.k})`) };
  }
  /** Everything but the chat cards, in the current layer: frames, review cards, widgets and windows. */
  private placeFrames() { this.placeGoals(); this.placeAutos(); this.placeReviews(); this.placeWidgets(); this.placeWins(); }

  /** Lays card `c` out in the current layer (as `into` when it is a moved copy, in the hand). */
  private place(c: Card, into: Card = c) {
    const L = this.L;
    if (!L) return;
    const t = into;
    if (t.L !== L) { L.el.append(t.el); t.L = L; }
    const b = this.spot(t.el, c.it, t.lv === -1), s = t.el.style;
    t.near = b.near;
    if (!b.near) { s.display = "none"; t.lv = -1; return; }
    let { sx, sy, sw, sh } = b;
    if (t.state === "needs" && (sw < NEEDS_MIN[0] || sh < NEEDS_MIN[1])) { // however far out, one that needs you stays big enough to see and press
      const [w, h] = waitingSize(c.it, this.needsList().filter((o) => o.key !== c.key), b.S.z);
      sx -= (w - sw) / 2; sy -= (h - sh) / 2; sw = w; sh = h;
    }
    s.display = "";
    t.S = b.S; t.px = Math.round(sx); t.py = Math.round(sy);
    s.transform = b.at(t.px, t.py);
    s.width = `${Math.round(sw)}px`; s.height = `${Math.round(sh)}px`;
    s.borderRadius = `${Math.min(CARD_RADIUS * b.S.z, sw / 4, sh / 4).toFixed(1)}px`; // the box drawn under it has the same corners at every zoom
    const lv = levelOf(sw, sh), bigger = Math.abs(sw - t.sw) > 8 || Math.abs(sh - t.sh) > 8;
    t.sw = sw; t.sh = sh;
    t.el.dataset.room = sw < (COARSE.matches ? 64 : 56) || sh < (COARSE.matches ? 38 : 34) ? "0" : sh < 62 ? "1" : "2"; // far out: only its state's mark; its name in a line; in two
    t.el.dataset.slim = sw < 165 ? "1" : "";
    t.el.dataset.tight = sw < (COARSE.matches ? 112 : 96) ? "1" : ""; // its chip's word ("Needs you") would be cut: the mark alone, the word kept for a screen reader
    if (lv !== t.lv) { t.lv = lv; t.el.dataset.lv = String(lv); t.want = true; }
    if (t.want || bigger) this.draw(t);
    this.probe.changed = true; this.probe.layouts++;
  }

  /** The waiting cards far out again: which others wait, or where they are, says how much room each has. */
  private spread() { for (const c of this.cards.values()) if (c.state === "needs" && c.S && c.lv !== -1 && (c.it.w * c.S.z < NEEDS_MIN[0] || c.it.h * c.S.z < NEEDS_MIN[1])) this.place(c); }

  private tone(c: Card) { c.el.dataset.state = c.el.dataset.tone = c.state; }

  /** The store moved on: each card whose chat changed is drawn again, within its rate. */
  private changed() {
    if (this.widgets.size) this.widgetsChanged();
    if (this.wins.size) this.winsChanged();
    if (!this.cards.size) { this.syncReviews(); return; }
    const s = useApp.getState(), unlocked = useChatLocks.getState().unlocked, byId = new Map(s.chats.map((c) => [c.id, c]));
    const needing: Needing[] = [];
    let waits = false; // which ones wait has changed
    let listed = this.cards.size === this.listN; // the list of cards and their states ("N need you", the phone's list) as last sent
    for (const c of this.cards.values()) {
      const chat = c.it.chat, row = chat ? byId.get(chat) : undefined, st = chat ? s.streamingByChat[chat] ?? null : null;
      if (c.wasWorking && !st && chat) {
        if (s.activeChatId !== chat && this.entered?.chat !== chat) fresh.add(chat); // it finished while you weren't in it
        tails.drop(chat); // its end is read again, once the answer is saved
        if (s.appSettings.reviewQueue) restage(chat); // a turn in review mode may have left changes to look over
        window.setTimeout(() => { tails.drop(chat); c.last = ""; c.want = true; this.dirty.add(c); this.kick(); }, 800);
      }
      c.wasWorking = !!st;
      if (st) c.last = st.content;
      const sn = seenOf();
      if (row && (sn[chat] === undefined || (this.entered?.chat === chat && sn[chat]! < row.updatedAt))) { sn[chat] = row.updatedAt; saveSeen(); } // the chat you are in is seen as it goes
      const said = stateOf(chat, { exists: !!row || !s.chats.length, locked: !!row && isLockedNow(s.chats, chat, unlocked), streaming: st, approvals: yesOf(chat), questions: s.questionsByChat[chat]?.length ?? 0, unseen: fresh.has(chat) || (!!row && row.updatedAt > (sn[chat] ?? row.updatedAt)) });
      const { state } = c.it.sub?.status ? subState(c.it.sub.status, said) : said;
      if (state !== c.state) { waits ||= state === "needs" || c.state === "needs"; c.state = state; this.tone(c); c.want = true; if (c.L) this.place(c); listed = false; }
      if ((row?.title ?? "") !== c.named) { c.named = row?.title ?? ""; listed = false; }
      if (state === "needs") needing.push({ key: c.key, chat, x: c.it.x, y: c.it.y, w: c.it.w, h: c.it.h });
      const sig = this.sigOf(c, row, st);
      if (sig !== c.drawn) { c.want = true; this.dirty.add(c); }
    }
    if (waits) this.spread();
    if (!listed) { // made only when a state, a name or the cards changed, not for every new word written
      this.listN = this.cards.size;
      const rows: CardRow[] = [...this.cards.values()].map((c) => ({ key: c.key, chat: c.it.chat, x: c.it.x, y: c.it.y, w: c.it.w, h: c.it.h, state: c.state, title: !c.it.chat ? "Private chat" : c.it.sub?.title || c.named || (c.state === "gone" ? (this.away ? "A chat" : "Deleted chat") : "Untitled chat"),
        word: c.state === "gone" && this.away ? "On your computer" : stateOf(c.it.chat, { exists: c.state !== "gone", locked: c.state === "locked", streaming: s.streamingByChat[c.it.chat] ?? null, approvals: yesOf(c.it.chat), questions: s.questionsByChat[c.it.chat]?.length ?? 0, unseen: c.state === "done" }).word }));
      this.opts.needs?.(rows); this.frameBadges(needing);
    }
    for (const l of this.live) { // at most a few: their heads follow every change
      const c = this.cards.get(l.key), row = byId.get(l.chat);
      if (c) this.headLive(l, row?.title || "Untitled chat", stateOf(l.chat, { exists: c.state !== "gone", locked: c.state === "locked", streaming: s.streamingByChat[l.chat] ?? null, approvals: yesOf(l.chat), questions: s.questionsByChat[l.chat]?.length ?? 0, unseen: c.state === "done" }).word, c.state);
    }
    this.syncReviews();
    if (this.dirty.size && !this.raf && performance.now() - this.moved > SETTLE_MS) this.wake(Math.max(0, this.last + DRAW_GAP_MS - performance.now()));
    else if (this.dirty.size) this.kick();
  }

  // ── Review cards (step 5) ──

  private revs = new Map<string, Rev>();
  private revSig = "";
  private revHeld = false;
  private down = false; private revWait = false;

  /** What waits for your yes now, as review cards beside what it belongs to. Cheap when nothing of it changed. */
  private syncReviews() {
    const s = useApp.getState(), byId = new Map(s.chats.map((c) => [c.id, c])), mine = new Set<string>();
    const wants: Omit<Rev, "ofAt" | "el" | "title" | "word" | "body" | "L" | "on" | keyof Box>[] = [];
    const titles = new Map<string, string>();
    for (const c of this.cards.values()) {
      const chat = c.it.chat;
      if (!chat || mine.has(chat) || c.state === "gone" || c.state === "locked" || c.state === "private") continue;
      mine.add(chat);
      if (this.live.some((l) => l.chat === chat && l.shown)) continue; // its real chat is open in its card, with these same buttons
      const of = (c.it.sub?.of ?? c.it) as BoardItem & Box;
      titles.set(chat, c.it.sub?.title || byId.get(chat)?.title || "Untitled chat");
      const a = s.pendingApprovalByChat[chat]?.length ?? 0, ch = stagedOf(chat);
      if (a) wants.push({ key: `a|${chat}`, kind: "approval", chat, goal: "", card: null, of, n: a });
      if (s.questionsByChat[chat]?.length) wants.push({ key: `q|${chat}`, kind: "question", chat, goal: "", card: null, of, n: 1 });
      if (ch) wants.push({ key: `c|${chat}`, kind: "changes", chat, goal: "", card: null, of, n: ch });
    }
    if (!this.away) for (const ge of this.goalEls.values()) {
      const { g } = goalFor(ge.it.goal);
      for (const card of g?.cards ?? []) if (cardOpen(card)) { wants.push({ key: `g|${card.id}`, kind: "goal", chat: "", goal: ge.it.goal, card, of: ge.it, n: 1 }); titles.set(card.id, g!.title); }
    }
    const nameOf = (w: (typeof wants)[number]) => titles.get(w.card?.id ?? w.chat) ?? "";
    const sig = wants.map((w) => `${w.key}/${w.n}/${w.of.x},${w.of.y},${w.of.w},${w.of.h}/${nameOf(w)}/${w.card ? `${w.card.rating}${w.card.ticked}${w.card.comment}` : ""}`).join("|");
    if (sig === this.revSig) return;
    this.revSig = sig;
    const ofAt = (w: (typeof wants)[number]) => `${w.of.x},${w.of.y},${w.of.w},${w.of.h}`;
    const was = wants.map((w) => { const r = this.revs.get(w.key); return r && r.ofAt === ofAt(w) ? r : undefined; }), keep = new Set<string>();
    // While someone is drawing, or typing in one, the cards that are up hold their places even if something now lies there
    // (what is answered still goes, what is new still comes); they are placed again when that stops.
    const held = this.down || [...this.revs.values()].some((r) => r.el.contains(document.activeElement)) ? was : [];
    this.revWait = held.some(Boolean);
    const free = wants.map((_, i) => i).filter((i) => !held[i]), boxes: Box[] = wants.map((_, i) => held[i]!);
    const blocks = wants.length ? (this.items ?? []).map((it) => { const [x, y, x1, y1] = bounds(it); return { x, y, w: x1 - x, h: y1 - y }; }) : [];
    reviewPlaces(free.map((i) => wants[i]!), [...blocks, ...held.filter((r) => r !== undefined)], free.map((i) => was[i])).forEach((b, k) => { boxes[free[k]!] = b; });
    wants.forEach((w, i) => {
      keep.add(w.key);
      const r = this.revs.get(w.key) ?? this.makeRev(w.key, w.kind, w.chat, w.goal);
      this.revs.set(w.key, r);
      Object.assign(r, { n: w.n, card: w.card, of: w.of, ofAt: ofAt(w) }, boxes[i]);
      const title = nameOf(w), word = reviewWord(w.kind, w.n);
      if (r.title.textContent !== title) r.title.textContent = title;
      drawChip(r.word, "needs", word);
      r.el.setAttribute("aria-label", `${word}: ${title}`);
    });
    for (const [k, r] of this.revs) if (!keep.has(k)) { r.el.remove(); this.revs.delete(k); }
    this.placeReviews();
    this.emitReviews();
  }

  private makeRev(key: string, kind: ReviewKind, chat: string, goal: string): Rev {
    const e = el("div", "mz-rc"), head = el("div", "mz-rc-head"), dot = el("span", "mz-gc-dot"), title = el("span", "mz-gc-title"), word = el("span", "mz-gc-chip"), body = el("div", "mz-rc-body");
    const open = el("button", "mz-gc-open"); open.type = "button";
    const label = kind === "goal" ? "Open the goal" : "Open this chat";
    open.title = label; open.setAttribute("aria-label", label);
    open.innerHTML = OPEN_ICON;
    open.addEventListener("click", (ev) => { ev.stopPropagation(); if (kind === "goal") openGoals(goal); else { markSeen(chat); this.opts.open(chat); } });
    head.append(dot, title, word, open);
    e.append(head, body);
    e.dataset.kind = kind; e.dataset.tone = "needs";
    e.style.display = "none"; // until it is placed near the view
    e.setAttribute("role", "region");
    const r: Rev = { ofAt: "", key, kind, chat, goal, card: null, of: null as unknown as BoardItem & Box, n: 0, x: 0, y: 0, w: 0, h: 0, el: e, title, word, body, L: null, on: false };
    // The wheel scrolls what it is over if that can scroll that way, else moves the board; with Ctrl it zooms the board.
    e.addEventListener("wheel", (ev) => { if (ev.ctrlKey || ev.metaKey || !scrolls(ev.target, e, ev.deltaY)) { ev.preventDefault(); this.opts.wheel?.(ev); } }, { passive: false });
    for (const t of ["touchstart", "touchmove", "touchend", "touchcancel"] as const) e.addEventListener(t, this.twoFingers, { passive: false });
    return r;
  }

  /** Each review card over the board in the current layer: its box on screen, if it is near and big enough to answer on. */
  private placeReviews(where?: (it: BoardItem) => BoardItem) {
    const L = this.L;
    if (!L) return;
    let flip = false;
    for (const r of this.revs.values()) {
      if (r.L !== L) { L.el.append(r.el); r.L = L; }
      const o = (where ? where(r.of) : r.of) as Box, st = r.el.style, b = this.spot(r.el, { x: r.x + o.x - r.of.x, y: r.y + o.y - r.of.y, w: r.w, h: r.h }, !r.on), { sx, sy, sw, sh, S } = b;
      const on = b.near && reviewReads(r, S.z);
      if (on !== r.on) { r.on = on; st.display = on ? "" : "none"; flip = true; }
      if (!on) continue;
      st.transform = b.at(sx, sy);
      st.width = `${Math.round(sw)}px`; st.height = `${Math.round(sh)}px`;
      st.borderRadius = `${Math.min(LOOK_RADIUS[wornLook] * S.z, sw / 4, sh / 4, LOOK_RADIUS[wornLook]).toFixed(1)}px`;
      this.probe.changed = true;
    }
    if (flip) this.emitReviews();
  }

  private emitReviews() { this.opts.reviews?.([...this.revs.values()].filter((r) => r.on).map((r) => ({ key: r.key, kind: r.kind, chat: r.chat, goal: r.goal, card: r.card, body: r.body }))); }

  /** What a card's words would be drawn from now; the same as last time draws nothing. */
  private sigOf(c: Card, row: Chat | undefined, st: StreamingState | null): string {
    const s = useApp.getState(), chat = c.it.chat;
    const sub = c.it.sub, k = sub ? `${sub.status ?? "lead"}/${sub.attempts ?? 0}/${(sub.spent ?? 0).toFixed(2)}/${sub.title ?? ""}` : "";
    const lanes = c.lv === 2 ? Object.values(s.perspectiveStreamsByChat[chat] ?? {}) : [], live = c.lv === 2 ? [st, ...lanes].map((x) => (x ? `${x.content.length}/${x.reasoning.length}/${x.phase}/${x.runningTool ?? ""}/${x.pendingTools.reduce((n, t) => n + 1 + t.args.length, 0)}` : "")).join() + `/${s.messagesByChat[chat]?.length ?? 0}` : "";
    return `${k}|${c.state}|${c.lv}|${row?.title ?? ""}|${row?.updatedAt ?? 0}|${row?.zoneId ?? ""}|${c.lv > 0 && st ? st.content.length + "/" + (st.runningTool ?? "") : ""}|${live}|${s.pendingApprovalByChat[chat]?.length ?? 0}/${staged.get(chat)?.n ?? 0}|${s.questionsByChat[chat]?.[0]?.id ?? ""}`;
  }

  /** Puts the card's words in (`now`: all of it in this frame, not in slices): its name and state, and as its width allows, what it is doing and the end of the chat. */
  private draw(c: Card, now = false) {
    if (c.covered) { c.want = true; this.dirty.delete(c); return; } // its real chat lies over it: drawn when that goes
    c.want = false; c.at = this.last = performance.now(); this.dirty.delete(c);
    const s = useApp.getState(), chat = c.it.chat, row = chat ? s.chats.find((x) => x.id === chat) : undefined, st = chat ? s.streamingByChat[chat] ?? null : null;
    c.drawn = this.sigOf(c, row, st);
    if (c.lv < 0) return;
    const said = stateOf(chat, { exists: c.state !== "gone", locked: c.state === "locked", streaming: st, approvals: c.state === "needs" ? yesOf(chat) : 0, questions: c.state === "needs" ? s.questionsByChat[chat]?.length ?? 0 : 0, unseen: c.state === "done" });
    const sub = c.it.sub, { word } = sub?.status ? subState(sub.status, said, sub.note) : said;
    const away = c.state === "gone" && this.away; // a board from the computer, on a phone working on its own
    const title = !chat ? "Private chat" : sub?.title || row?.title || (c.state === "gone" ? (away ? "A chat" : "Deleted chat") : "Untitled chat");
    const words = c.lv > 0 && !!row && (c.state === "working" || c.state === "needs" || c.state === "done" || c.state === "idle" || c.state === "failed");
    // Close up it is the chat itself; where that can't be (too many in sight), or further out, its last words.
    const deep = words && c.lv === 2 && this.drawThread(c, row, st, now);
    if (!words) { this.dropThread(c); if (c.state === "locked" || c.state === "gone") c.last = ""; } // locked, deleted, finished: nothing of it stays on the page
    const lv = c.lv === 2 && words && !deep ? 1 : c.lv;
    c.el.dataset.lv = String(lv); c.el.dataset.deep = deep ? "1" : "";
    const what = c.state === "needs" ? this.asks(chat) : "";
    // A goal's card: whose it is, its tries and what it has cost.
    const meta = sub ? [sub.item ? `Try ${Math.max(1, sub.attempts ?? 1)}` : "Lead", money(sub.spent ?? 0)].join(" · ") : "";
    if (sub) c.el.dataset.sub = sub.item ? "item" : "lead";
    drawFace(c, lv, { title, state: c.state, word: away ? "On your computer" : word, zone: c.state === "locked" ? null : zoneById(s, row?.zoneId)?.accentColor, at: c.state === "locked" || c.state === "gone" ? 0 : row?.updatedAt,
      line: lv === 1 ? what || (c.state === "working" ? word : "") : "", meta });
    c.el.setAttribute("aria-label", `${title}: ${word}${meta ? `, ${meta}` : ""}`);
    let last: HTMLElement[] = [];
    if (words && !deep) {
      const tail = tails.get(chat, row.updatedAt);
      const msgs = (tail?.messages ?? []).map((m) => ({ role: m.role, text: m.text })), now = st?.content ?? c.last;
      if (now) msgs.push({ role: "assistant", text: now });
      last = tailOf(msgs, charsFor(c.sw, c.sh - (sub ? 18 : 0) - (what || c.state === "working" ? 40 : 24))).map((b) => el("div", `mz-gc-${b.k}`, b.s));
    }
    c.body.replaceChildren(...last);
    this.drawAsk(c, lv === 2 ? what : "");
    this.probe.changed = true; this.probe.updates++;
  }

  /** What chat `chat` waits for, in a line; it is answered on its review card beside it, with the chat's own buttons (step 5). */
  private asks(chat: string): string {
    const s = useApp.getState(), a = s.pendingApprovalByChat[chat]?.[0], q = s.questionsByChat[chat]?.[0], ch = staged.get(chat)?.n ?? 0;
    return a ? approvalLine(a.name, a.arguments) : q ? (q.questions.length === 1 ? q.questions[0]!.question : `${q.questions.length} questions`) : ch ? reviewWord("changes", ch) : "";
  }

  /** Close up: the end of the chat in its own message components. False when there is no room for one more (MAX_THREADS). */
  private drawThread(c: Card, row: Chat, st: StreamingState | null, now: boolean): boolean {
    if (!c.thread) {
      const on = [...this.cards.values()].filter((x) => x.thread);
      if (on.length >= MAX_THREADS) {
        const spare = on.filter((x) => x.lv !== 2 || !this.box(x.it, this.L!.S).seen).sort((a, b) => a.at - b.at)[0];
        if (!spare) return false;
        this.dropThread(spare);
      }
      const e = el("div", "mz-gc-thread");
      e.inert = true; // to look at: the card is clicked into to use it
      if (c.body.firstChild) e.append(c.body.cloneNode(true)); // the words it had stay until the chat is drawn (React then clears them)
      c.ask.before(e);
      c.thread = { ...threadIn(e), el: e };
    }
    const rows = rowsFor(row.id, row.updatedAt);
    // Nothing read yet: its room stays empty for a moment rather than showing words that then change.
    if (rows) c.thread.draw({ chatId: row.id, rows, streaming: st ?? undefined, lanes: useApp.getState().perspectiveStreamsByChat[row.id], w: c.sw, h: c.sh, at: Date.now() }, now);
    this.drew = true; this.lastDeep = performance.now();
    return true;
  }
  private dropThread(c: Card) {
    if (!c.thread) return;
    c.thread.drop(); c.thread.el.remove(); c.thread = null;
  }

  /** Under the chat close up, what it waits for; on a sub-agent's card that couldn't finish, why, and Retry. */
  private drawAsk(c: Card, what: string) {
    const sub = c.it.sub;
    if (c.state === "failed" && sub?.item && c.lv >= 1) {
      const b = el("button", "mz-gc-btn yes", "Retry"); b.type = "button";
      b.addEventListener("click", (ev) => { ev.stopPropagation(); b.disabled = true; api.retryGoalItem(sub.goal, sub.item!).catch((e) => { b.disabled = false; b.title = String(e instanceof Error ? e.message : e); }); });
      const row = el("div", "mz-gc-btns"); row.append(b);
      c.ask.replaceChildren(...(sub.note ? [el("div", "mz-gc-what", sub.note.split("\n")[0]!)] : []), row);
    } else c.ask.replaceChildren(...(what ? [el("div", "mz-gc-what", what)] : []));
  }

  /** Three or more that need you in one frame: a count on the frame. */
  private frameBadges(needing: Needing[]) {
    this.badges.forEach((b) => b.remove()); this.badges = [];
    if (needing.length < 3 || !this.L || !this.items) return;
    for (const f of this.items) {
      if (f.t !== "frame") continue;
      const n = needing.filter((c) => c.x >= f.x && c.y >= f.y && c.x + c.w <= f.x + f.w && c.y + c.h <= f.y + f.h).length;
      if (n < 3) continue;
      const b = el("div", "mz-gc-count", `${n} need you`), S = this.L.S; b.dataset.tone = "needs";
      b.style.transform = `translate(${Math.round(S.x + (f.x + f.w) * S.z)}px,${Math.round(S.y + f.y * S.z - 26)}px) translateX(-100%)`;
      this.L.el.append(b); this.badges.push(b);
    }
  }

  // ── Goal frames ──

  /** Each goal frame over the board in the current layer: its band, its line and branches, those not started, its end. */
  private goalHeld = false;
  private placeGoals(where?: (it: BoardItem) => BoardItem) {
    const L = this.L;
    if (!L) return;
    for (const ge of this.goalEls.values()) {
      if (ge.L !== L) { L.el.append(ge.el); ge.L = L; }
      const st = ge.el.style, { sx, sy, sw, sh, near, S, at } = this.spot(ge.el, (where ? where(ge.it) : ge.it) as BoardGoal, !ge.drawn || st.display === "none");
      st.display = near ? "" : "none";
      if (!near) continue;
      st.transform = at(sx, sy);
      st.width = `${Math.round(sw)}px`; st.height = `${Math.round(sh)}px`;
      st.borderRadius = `${(Math.min(LOOK_RADIUS[wornLook] * 1.5, ge.it.w / 6, ge.it.h / 6) * S.z).toFixed(1)}px`; // as its ground's on the canvas
      const sig = `${goalVer}|${Math.round(sw)}|${Math.round(sh)}`;
      if (sig !== ge.drawn) { ge.drawn = sig; this.drawGoal(ge, S.z); }
      this.probe.changed = true;
    }
  }

  /** A frame's band, `hh` high on the board now: no higher than a chat card's own header needs, however close the view; its mark, name and level. */
  private bandOf(hh: number, icon: string, name: string): { head: HTMLDivElement; title: HTMLSpanElement; lv: 0 | 1 | 2 } {
    const lv = hh < 14 ? 0 : hh < 30 ? 1 : 2, big = wornLook === "glance", touch = COARSE.matches;
    const head = el("div", "mz-goal-head"), flag = el("span", "mz-goal-flag"), title = el("span", "mz-goal-title", name);
    head.style.height = `${lv === 2 ? Math.min(Math.max(hh, touch ? 44 : 30), big ? 60 : 44) : hh}px`;
    head.style.fontSize = `${Math.max(smallest(), Math.min(big ? 19 : 14, hh * 0.36)).toFixed(1)}px`;
    head.dataset.lv = String(lv);
    flag.innerHTML = `<svg viewBox="0 0 16 16" width="1.1em" height="1.1em" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${icon}</svg>`;
    head.append(flag, title);
    return { head, title, lv };
  }

  private drawGoal(ge: GoalEl, z: number) {
    const f = ge.it, { g, gone, failed } = goalFor(f.goal), e = ge.el, look = wornLook;
    e.replaceChildren();
    const { head, title, lv } = this.bandOf(GOAL_HEAD * z, WINDOW_ICON.goal!, g?.title ?? (gone ? (this.away ? "A goal" : "Deleted goal") : "Goal"));
    e.setAttribute("aria-label", `Goal: ${title.textContent}`);
    e.dataset.tone = "idle";
    if (!g) {
      head.append(el("span", "mz-goal-meta", gone ? (this.away ? "On your computer" : "This goal was deleted") : failed ? "Couldn't load this goal" : "Reading the goal…"));
      e.append(head);
      return;
    }
    const n = g.items.length, inn = g.items.filter((i) => i.status === "merged" || i.status === "done").length, working = g.status === "running" ? g.items.filter((i) => i.status === "working").length : 0, ready = g.cards.filter(cardOpen).length;
    const state = working ? `${working} working` : STATUS_LABEL[g.status] ?? g.status, spent = `${money(g.spentUsd)}${g.capUsd != null ? ` of ${money(g.capUsd)}` : ""}`;
    e.dataset.tone = working ? "working" : ready || g.status === "capped" ? "needs" : "idle";
    // What the band says first is the look's: how it is going, how far it is, a row of figures, or the name on the theme's colour.
    const chip = el("span", "mz-gc-chip mz-goal-chip"), tone: CardState = working ? "working" : g.status === "capped" || g.status === "paused" ? "needs" : g.status === "done" ? "finished" : "idle";
    chip.dataset.tone = tone; drawChip(chip, tone, state);
    const meta = (t: string) => el("span", "mz-goal-meta", t), far = el("b", "mz-goal-far", n ? `${inn} ` : ""); if (n) far.append(el("small", "", `of ${n}`));
    if (look === "chat") head.append(chip, meta(`${n ? `${inn} of ${n} done` : "No plan yet"}, ${spent}`));
    else if (look === "ledger") {
      const facts = el("dl", "mz-goal-facts");
      for (const [k, v] of [...(n ? [["Done", `${inn} / ${n}`]] : []), ...(working ? [["Working", String(working)]] : [["", state]]), ["Spent", spent.replace(" of ", " / ")]] as [string, string][]) { const d = el("div", ""); if (k) d.append(el("dt", "", k)); d.append(el("dd", "", v)); facts.append(d); }
      head.append(facts);
    } else head.append(meta(`${n ? "" : "No plan yet, "}${state}, ${spent}`), far);
    const open = el("button", "mz-gc-open mz-goal-open"); open.type = "button"; open.title = "Open goal"; open.setAttribute("aria-label", "Open goal"); open.innerHTML = OPEN_ICON;
    open.addEventListener("click", (ev) => { ev.stopPropagation(); openGoals(f.goal); });
    head.append(open);
    if (ready) { // at any size: its review cards are drawn only once there is room to read them
      const see = el("button", "mz-goal-look", lv === 2 ? `${ready} ready for your look` : `${ready} ready`); see.type = "button";
      see.title = `${ready} ready for your look`; see.dataset.tone = "needs";
      see.addEventListener("click", (ev) => { ev.stopPropagation(); const r = [...this.revs.values()].find((x) => x.goal === f.goal); if (r) this.opts.look?.(r); });
      title.after(see);
    }

    // The goal's line, its branches and the end, in board units over the frame (lines stay as thin on screen at any zoom).
    const s = goalLayout(f, g), L = goalLines(s), NS = "http://www.w3.org/2000/svg";
    const svg = document.createElementNS(NS, "svg");
    svg.setAttribute("class", "mz-goal-lines");
    svg.setAttribute("viewBox", `${f.x} ${f.y} ${f.w} ${f.h}`);
    svg.setAttribute("preserveAspectRatio", "none");
    svg.setAttribute("aria-hidden", "true");
    const path = (d: string, cls: string) => { if (!d) return; const p = document.createElementNS(NS, "path"); p.setAttribute("d", d); p.setAttribute("class", cls); p.setAttribute("vector-effect", "non-scaling-stroke"); svg.append(p); };
    // The line runs to the end; what is done or being worked on has filled it, up to the furthest of them.
    const reach = s.slots.reduce((m, t) => ((finishedStatus(t.status) && t.status !== "skipped") || t.status === "working" ? Math.max(m, t.jx) : m), g.status === "done" ? s.end[0] : s.x0);
    path(`M${s.x0} ${s.trunkY}H${s.end[0]}`, "trunk");
    L.stems.forEach((t, i) => { const c = s.slots[i]!; path(t.kind === "lit" ? `M${c.jx} ${s.trunkY}V${c.above ? c.y + c.h : c.y}` : t.d, t.kind); });
    if (reach > s.x0) path(`M${s.x0} ${s.trunkY}H${reach}`, "done");
    const end = el("div", "mz-goal-end"), k = Math.min(1, Math.max(0.3, z * 1.6));
    end.dataset.on = g.status === "done" ? "1" : "";
    e.style.setProperty("--k", k.toFixed(2));
    Object.assign(end.style, { left: `${(s.end[0] - f.x) * z}px`, top: `${(s.trunkY - f.y) * z}px`, fontSize: `${k.toFixed(2)}px` }); // its size is in em (styles.css)
    end.innerHTML = mark(WINDOW_ICON.goal!);
    e.append(svg, end, head);

    // Sub-agents not started yet (no chat to show): a quiet outline on the line, in order.
    for (const t of s.slots) {
      if (t.chat && !this.away) continue;
      const box = el("div", "mz-goal-wait");
      Object.assign(box.style, { left: `${(t.x - f.x) * z}px`, top: `${(t.y - f.y) * z}px`, width: `${t.w * z}px`, height: `${t.h * z}px` });
      box.dataset.s = t.status;
      box.dataset.lv = t.w * z < 90 || t.h * z < 26 ? "0" : t.h * z < 54 ? "1" : "2";
      box.append(el("span", "mz-goal-n", String(t.i + 1)), el("span", "mz-goal-wt", t.title), el("span", "mz-goal-ww", t.status === "pending" && (g.status === "running" || g.status === "paused" || g.status === "planning") ? "Waiting to start" : this.away ? "On your computer" : t.status === "skipped" ? "Skipped" : "Not started"));
      e.append(box);
    }
    const endN = el("div", "mz-goal-endw", g.status === "done" ? "Done" : n ? `${inn} of ${n}` : "");
    Object.assign(endN.style, { left: `${(s.end[0] - f.x) * z}px`, top: `${(s.trunkY - f.y) * z + Math.max(8, 14 * k)}px`, fontSize: `${Math.max(smallest(), Math.min(15, 15 * z * 1.2)).toFixed(1)}px` });
    if (z * 30 >= 8) e.append(endN);
    if (!n && f.w * z >= 120) { // no plan yet: say so, at a size that reads at any zoom (screen px, like the line's width)
      const none = el("div", "mz-goal-none", "No steps planned yet");
      Object.assign(none.style, { left: `${f.w * z * 0.62}px`, top: `${(s.trunkY - f.y) * z + 16}px` });
      e.append(none);
    }
  }

  // ── Automation frames (step 8) ──

  /** Each automation frame over the board in the current layer: its band, its nodes and the arrows between them. */
  private placeAutos(where?: (it: BoardItem) => BoardItem) {
    const L = this.L;
    if (!L) return;
    for (const ae of this.autoEls.values()) {
      if (ae.L !== L) { L.el.append(ae.el); ae.L = L; }
      const st = ae.el.style, f = (where ? where(ae.it) : ae.it) as BoardAuto, { sx, sy, sw, sh, near, S, at } = this.spot(ae.el, f, !ae.drawn || st.display === "none");
      st.display = near ? "" : "none";
      if (!near) continue;
      st.transform = at(sx, sy);
      st.width = `${Math.round(sw)}px`; st.height = `${Math.round(sh)}px`;
      st.borderRadius = `${(Math.min(LOOK_RADIUS[wornLook] * 1.5, f.w / 6, f.h / 6) * S.z).toFixed(1)}px`;
      const sig = `${autoVer}|${Math.round(sw)}|${Math.round(sh)}|${ae.run}|${ae.edit}`;
      if (sig !== ae.drawn && !(ae.edit && ae.el.contains(document.activeElement))) { ae.drawn = sig; this.drawAuto(ae, f, S.z); } // never under the typing
      this.probe.changed = true;
    }
  }

  private drawAuto(ae: AutoEl, f: BoardAuto, z: number) {
    const { t, gone, runs } = this.away ? { t: null, gone: true, runs: [] } : autoFor(f.trigger), e = ae.el;
    e.replaceChildren();
    const { head, title } = this.bandOf(AUTO_HEAD * z, WINDOW_ICON.automations!, t?.name || (gone ? (this.away ? "An automation" : "Deleted automation") : "Automation"));
    e.setAttribute("aria-label", `Automation: ${title.textContent}`);
    e.dataset.tone = "idle";
    if (!t) {
      head.append(el("span", "mz-goal-meta", gone ? (this.away ? "On your computer" : "This automation was deleted") : "Reading the automation…"));
      e.append(head);
      return;
    }
    const btn = (cls: string, text: string, on: () => Promise<unknown> | void, label?: string, svg?: string) => {
      const b = el("button", cls, text); b.type = "button"; if (label) b.setAttribute("aria-label", label);
      if (svg) { b.innerHTML = svg; b.title = label!; }
      b.addEventListener("click", (ev) => { ev.stopPropagation(); const p = on(); if (p) { b.disabled = true; p.catch((err) => { b.title = String(err instanceof Error ? err.message : err); }).finally(() => { b.disabled = false; }); } });
      return b;
    };
    const chip = btn("mz-auto-on", t.enabled ? "On" : "Off", () => api.setTriggerEnabled(t.id, !t.enabled).then(() => readAutos([t.id])), t.enabled ? "On: press to pause it" : "Off: press to turn it on");
    chip.dataset.tone = t.enabled ? "done" : "idle";
    chip.setAttribute("aria-pressed", String(t.enabled));
    const meta = el("span", "mz-goal-meta", `${money(t.spentTodayUsd)}${t.dailyCapUsd != null ? ` of ${money(t.dailyCapUsd)}` : ""} today, ${t.maxPerHour} runs an hour at most`);
    // The last runs as dots, oldest on the left: one opens that run on the nodes, again the latest.
    const shown = runs.find((r) => r.id === ae.run) ?? runs[0] ?? null;
    e.dataset.tone = shown?.status === "waiting" ? "needs" : shown?.status === "running" ? "working" : "idle";
    const dots = el("span", "mz-auto-dots");
    for (const r of [...runs].reverse()) {
      const when = new Date(r.firedAt).toLocaleString(undefined, { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
      const d = btn("mz-auto-dot", "", () => { ae.run = r === shown && ae.run ? null : r.id; this.placeAutos(); }, `Run of ${when}: ${RUN_WORD[r.status] ?? r.status}${r === shown ? " (shown)" : ""}`);
      d.title = d.getAttribute("aria-label")!;
      d.dataset.s = r.status; if (r === shown) d.dataset.on = "1";
      dots.append(d);
    }
    const run = btn("mz-goal-run", "Run now", () => api.fireTrigger(t.id).then(() => { ae.run = null; }));
    const list = btn("mz-gc-open mz-goal-open", "", () => { useApp.setState({ settingsTab: "automations" }); useApp.getState().openSettings(); }, "Open Automations", OPEN_ICON);
    head.append(chip, meta, dots, run, list);

    const nodes = autoNodes(t), boxes = autoLayout(f, nodes), states = autoStates(nodes, shown);
    const NS = "http://www.w3.org/2000/svg", svg = document.createElementNS(NS, "svg");
    svg.setAttribute("class", "mz-goal-lines");
    svg.setAttribute("viewBox", `${f.x} ${f.y} ${f.w} ${f.h}`);
    svg.setAttribute("preserveAspectRatio", "none");
    svg.setAttribute("aria-hidden", "true");
    const path = (d: string, cls: string) => { const p = document.createElementNS(NS, "path"); p.setAttribute("d", d); p.setAttribute("class", cls); p.setAttribute("vector-effect", "non-scaling-stroke"); svg.append(p); };
    const kindOf = (s: AutoState) => s === "working" ? "lit" : s === "done" ? "done" : s === "failed" ? "failed" : s === "skipped" ? "finished" : "waiting";
    const lines = autoLines(boxes);
    for (const l of lines) if (kindOf(states[l.into]!.state) !== "lit") path(l.d, kindOf(states[l.into]!.state));
    for (const l of lines) if (kindOf(states[l.into]!.state) === "lit") path(l.d, "lit"); // over the rest
    for (const l of lines) path(`M${l.head[0] - 10} ${l.head[1] - 6}L${l.head[0]} ${l.head[1]}L${l.head[0] - 10} ${l.head[1] + 6}`, `${kindOf(states[l.into]!.state)} head`);
    e.append(svg, head);

    const zones = useApp.getState().zones;
    const save = (change: (x: TriggerInput) => void) => { const x = inputOf(t); change(x); return api.upsertTrigger(x).then(() => { ae.edit = null; readAutos([t.id]); }); };
    const setStep = (i: number, step: TriggerStep | null) => save((x) => { const all = [...(x.steps ?? [])]; if (step) all[i] = step; else all.splice(i, 1); x.steps = all; });
    nodes.forEach((n, k) => {
      const b = boxes[k]!, s = states[n.key]!, sw = b.w * z, sh = b.h * z;
      const box = el("div", "mz-gc mz-an");
      Object.assign(box.style, { transform: `translate(${Math.round((b.x - f.x) * z)}px,${Math.round((b.y - f.y) * z)}px)`, width: `${Math.round(sw)}px`, height: `${Math.round(sh)}px`, borderRadius: `${Math.min(LOOK_RADIUS[wornLook] * z, sw / 4, sh / 4).toFixed(1)}px` });
      box.dataset.state = box.dataset.tone = AUTO_TONE[s.state]; box.dataset.kind = n.kind; box.dataset.node = n.key;
      const lv = sw < 110 || sh < 40 ? 0 : sw < 200 || sh < 110 ? 1 : 2;
      box.dataset.lv = String(lv);
      const zone = n.zoneId ? zones.find((x) => x.id === n.zoneId)?.name ?? "A deleted zone" : "";
      box.setAttribute("aria-label", `${n.title}${zone ? `, ${zone}` : ""}: ${s.word || n.body}`);
      if (lv === 0) { e.append(box); return; }
      const grip = el("div", "mz-gc-head mz-an-grip"), icon = el("span", "mz-an-icon"), name = el("span", "mz-gc-title", n.title), word = NODE_WORD[s.state] ?? "", says = s.word.replace(/^✓ /, "").replace(/^./, (c) => c.toUpperCase());
      icon.innerHTML = mark(NODE_ICON[n.kind] ?? "");
      grip.append(icon, name);
      if (word) { const c = el("span", "mz-gc-chip"); c.dataset.tone = AUTO_TONE[s.state]; drawChip(c, AUTO_TONE[s.state], n.kind === "if" && s.state === "done" ? "Yes" : word); grip.append(c); }
      if (lv === 2 && n.i >= 0 && !ae.edit) grip.append(btn("mz-gc-open", "×", () => setStep(n.i, n.kind === "if" ? { ...t.steps[n.i]!, if: null } : null), `Take ${n.title.toLowerCase()} out`));
      box.append(grip);
      this.nodeDrag(ae, f, n.key, grip, box, b, z);
      if (ae.edit === n.key && lv === 2 && (n.kind === "run" || n.kind === "ok" || n.kind === "if")) {
        // Changed here, saved into the automation itself: the Automations list shows the same.
        const step = n.i >= 0 ? t.steps[n.i]! : null;
        const form = el("div", "mz-an-form");
        let pick: HTMLSelectElement | null = null;
        if (n.kind === "run") {
          pick = el("select", "mz-an-zonepick"); pick.setAttribute("aria-label", "Zone");
          for (const zz of zones) { const o = el("option", "", zz.name); o.value = zz.id; o.selected = zz.id === (n.zoneId ?? ""); pick.append(o); }
        }
        if (n.kind === "if") {
          // An "only if" check: how it asks and what for; the step it looks at stays as it was.
          const was = step!.if!;
          const how = el("select", "mz-an-zonepick"); how.setAttribute("aria-label", "Only if");
          for (const [v, w] of [["contains", "the answer contains"], ["notContains", "the answer doesn't contain"], ["model", "the model says yes to"]] as const) { const o = el("option", "", w); o.value = v; o.selected = v === was.type; how.append(o); }
          const what = el("input", "mz-an-text") as HTMLInputElement; what.setAttribute("aria-label", "Text or question"); what.value = was.type === "model" ? was.question : was.text;
          const keep = btn("mz-gc-btn yes", "Save", () => setStep(n.i, { ...step!, if: how.value === "model" ? { type: "model", question: what.value, ...(was.step ? { step: was.step } : {}) } : { type: how.value as "contains" | "notContains", text: what.value, ...(was.step ? { step: was.step } : {}) } } as TriggerStep));
          const drop = btn("mz-gc-btn", "Cancel", () => { ae.edit = null; this.placeAutos(); });
          for (const x of [how, what]) x.addEventListener("keydown", (ev) => { ev.stopPropagation(); if ((ev as KeyboardEvent).key === "Escape") { ae.edit = null; this.placeAutos(); } });
          const r = el("div", "mz-gc-btns"); r.append(keep, drop);
          form.append(how, what, r); box.append(form); e.append(box);
          queueMicrotask(() => what.focus({ preventScroll: true }));
          return;
        }
        const text = el("textarea", "mz-an-text"); text.value = n.body; text.setAttribute("aria-label", n.kind === "run" ? "Prompt" : "What it asks");
        text.placeholder = n.kind === "run" ? "What this step does ({{previous}} is the last answer)" : "Approve to carry on: {{previous}}";
        const ok = btn("mz-gc-btn yes", "Save", () => n.kind === "ok" ? setStep(n.i, { ...(step as TriggerStep), message: text.value } as TriggerStep)
          : n.i < 0 ? save((x) => { x.prompt = text.value; x.zoneId = pick?.value || x.zoneId; })
          : setStep(n.i, { ...(step as TriggerStep), type: "run", prompt: text.value, zoneId: pick?.value || null } as TriggerStep));
        const no = btn("mz-gc-btn", "Cancel", () => { ae.edit = null; this.placeAutos(); });
        for (const x of [pick, text]) x?.addEventListener("keydown", (ev) => { ev.stopPropagation(); if ((ev as KeyboardEvent).key === "Escape") { ae.edit = null; this.placeAutos(); } });
        const row = el("div", "mz-gc-btns"); row.append(ok, no);
        form.append(...(pick ? [pick] : []), text, row);
        box.append(form);
        e.append(box);
        queueMicrotask(() => text.focus({ preventScroll: true }));
        return;
      }
      if (lv === 2 && n.body) box.append(el("div", "mz-an-body", n.body));
      if (says && says !== word && says !== "Yes" && s.state !== "idle" && !says.startsWith("Waiting for")) box.append(el("div", "mz-gc-word", says)); // more than its chip has: why it failed, what set it off
      if (zone) box.append(el("div", "mz-an-zone", zone));
      const row = el("div", "mz-gc-btns");
      if (lv === 2 && shown && s.state === "failed" && shown.status === "failed") row.append(btn("mz-gc-btn yes", "Retry", () => api.retryTriggerRun(shown.id).then(() => { ae.run = null; readAutos([t.id]); })));
      if (shown && s.state === "waiting" && shown.status === "waiting" && n.kind === "ok") row.append(btn("mz-gc-btn yes", "Tick", () => api.answerTriggerApproval(shown.id, true).then(() => readAutos([t.id]))), btn("mz-gc-btn", "Turn down", () => api.answerTriggerApproval(shown.id, false).then(() => readAutos([t.id]))));
      if (lv === 2 && s.chat) row.append(btn("mz-gc-btn", "Open chat", () => { markSeen(s.chat!); this.opts.open(s.chat!); }));
      if (lv === 2 && (n.kind === "run" || n.kind === "ok" || n.kind === "if") && !ae.edit) row.append(btn("mz-gc-btn", "Change", () => { ae.edit = n.key; this.placeAutos(); }));
      if (row.childElementCount) box.append(row);
      e.append(box);
    });
    // After the last node: another step, or a tick to wait for (at most 8 after the first run).
    const last = boxes.at(-1);
    if (last && t.steps.length < 8 && z * 260 >= 120 && !ae.edit) {
      const add = el("div", "mz-an-add");
      Object.assign(add.style, { left: `${(last.x + last.w + 24 - f.x) * z}px`, top: `${(last.y + last.h / 2 - f.y) * z}px` });
      add.append(btn("mz-gc-btn", "+ Step", () => save((x) => { x.steps = [...(x.steps ?? []), { type: "run", zoneId: null, prompt: "Carry on from this: {{previous}}" }]; })),
        btn("mz-gc-btn", "+ Tick", () => save((x) => { x.steps = [...(x.steps ?? []), { type: "approval", message: "" }]; })));
      e.append(add);
    }
  }

  /** The step node of automation frame `it` at board point (x, y), or the nearest within reach, and where on the frame an
   * arrow from it starts (its right side, as fractions of the frame): where an arrow from the frame starts. */
  autoNodeAt(it: BoardAuto, x: number, y: number): { key: string; af: [number, number] } | null {
    const { t } = autoFor(it.trigger);
    if (!t) return null;
    let best: { key: string; af: [number, number] } | null = null, d = 40;
    for (const b of autoLayout(it, autoNodes(t))) {
      const dx = Math.max(b.x - x, 0, x - b.x - b.w), dy = Math.max(b.y - y, 0, y - b.y - b.h), dd = Math.hypot(dx, dy);
      if (dd <= d && /^s\d+$/.test(b.key)) { d = dd; best = { key: b.key, af: autoAnchor(it, b) }; }
    }
    return best;
  }
  /** Whether automation `id` is on, as last read. */
  autoOn(id: string): boolean { return !!autoFor(id).t?.enabled; }

  /** A node is moved by its head: where it is let go is stored on the frame (`np`), nothing in the automation. */
  private nodeDrag(ae: AutoEl, f: BoardAuto, key: string, grip: HTMLElement, box: HTMLElement, b: Box, z: number) {
    grip.addEventListener("pointerdown", (ev) => {
      if (ev.button !== 0 || (ev.target as HTMLElement).closest("button")) return;
      ev.stopPropagation(); ev.preventDefault();
      grip.setPointerCapture(ev.pointerId);
      const x0 = ev.clientX, y0 = ev.clientY, base = box.style.transform;
      let dx = 0, dy = 0;
      const move = (m: PointerEvent) => { dx = m.clientX - x0; dy = m.clientY - y0; box.style.transform = `${base} translate(${dx}px,${dy}px)`; };
      const up = () => {
        grip.removeEventListener("pointermove", move); grip.removeEventListener("pointerup", up); grip.removeEventListener("pointercancel", up);
        if (Math.hypot(dx, dy) < 3) { box.style.transform = base; return; }
        const at: [number, number] = [Math.round(b.x - f.x + dx / z), Math.round(b.y - f.y + dy / z)];
        this.opts.autoMove?.(ae.it, key, at, autoAnchor(f, { x: f.x + at[0], y: f.y + at[1], w: b.w, h: b.h }));
      };
      grip.addEventListener("pointermove", move); grip.addEventListener("pointerup", up); grip.addEventListener("pointercancel", up);
    });
  }

  // ── Widgets (step 7) ──

  private wHeld = false;

  /** What of the store a widget shows moved on (not every new word written: only a chat starting, stopping or changing
   * tool, a name, an approval or question, a lock): the widgets are drawn again, within the rate. */
  private widgetsChanged() {
    const s = useApp.getState(), now = new Set<string>();
    let sig = "";
    for (const [id, st] of Object.entries(s.streamingByChat)) if (st) { now.add(id); sig += `${id}:${st.runningTool ?? st.pendingTools?.at(-1)?.name ?? ""}:${st.content ? 1 : 0},`; }
    for (const id of this.wStreaming) if (!now.has(id)) { spendStale(); break; } // a turn ended: today's spend moved
    this.wStreaming = now;
    const seen = [s.chats, s.pendingApprovalByChat, s.questionsByChat, useChatLocks.getState().unlocked, sig, s.activeChatId];
    if (seen.every((v, i) => v === this.wSeen[i])) return;
    this.wSeen = seen;
    this.wDirty = true;
    this.kick();
  }

  private makeWidget(key: string, it: BoardWidget, z: number): WidgetEl {
    const f = makeWidgetFace(), e = f.el;
    e.style.zIndex = String(z);
    e.style.display = "none"; // until it is placed near the view
    e.setAttribute("role", "region");
    // The wheel moves the board (a widget lists only what fits); two fingers too, never the page.
    e.addEventListener("wheel", (ev) => { ev.preventDefault(); this.opts.wheel?.(ev); }, { passive: false });
    for (const t of ["touchstart", "touchmove", "touchend", "touchcancel"] as const) e.addEventListener(t, this.twoFingers, { passive: false });
    return { ...f, key, it, z, bar: null, more: false, L: null, lv: -1, sw: 0, sh: 0, drawn: "", asked: -1e9 };
  }

  /** Each widget over the board in the current layer; drawn again when its size on screen changed much. */
  private placeWidgets(where?: (it: BoardItem) => BoardItem) {
    const L = this.L;
    if (!L) return;
    for (const w of this.widgets.values()) {
      if (w.L !== L) { L.el.append(w.el); w.L = L; }
      const st = w.el.style, { sx, sy, sw, sh, near, S, at } = this.spot(w.el, (where ? where(w.it) : w.it) as BoardWidget, w.lv === -1);
      if (!near) { if (w.lv !== -1) { st.display = "none"; w.lv = -1; } continue; }
      st.display = "";
      st.transform = at(sx, sy);
      st.width = `${Math.round(sw)}px`; st.height = `${Math.round(sh)}px`;
      st.borderRadius = `${Math.min(LOOK_RADIUS[wornLook] * S.z, sw / 4, sh / 4).toFixed(1)}px`;
      const lv = sw < 120 || sh < 60 ? 0 : sw >= 260 && sh >= 200 ? 2 : 1;
      if (lv !== w.lv || Math.abs(sw - w.sw) > 8 || Math.abs(sh - w.sh) > 8) { w.lv = lv; w.el.dataset.lv = String(lv); w.sw = sw; w.sh = sh; this.drawWidget(w); }
      this.probe.changed = true;
    }
  }

  /** The chats as a widget lists them: every chat you'd find in the sidebar (not sub-agents'), with its state in a word. */
  private widgetChats(): WidgetChat[] {
    const s = useApp.getState(), unlocked = useChatLocks.getState().unlocked, sn = seenOf();
    return s.chats.filter((c) => !c.initiatedByZoneId).map((c) => {
      const { state, word } = stateOf(c.id, { exists: true, locked: isLockedNow(s.chats, c.id, unlocked), streaming: s.streamingByChat[c.id] ?? null, approvals: yesOf(c.id), questions: s.questionsByChat[c.id]?.length ?? 0, unseen: fresh.has(c.id) || c.updatedAt > (sn[c.id] ?? c.updatedAt) });
      return { id: c.id, title: c.title || "Untitled chat", zoneId: c.zoneId, projectId: c.projectId, updatedAt: c.updatedAt, state, word };
    });
  }

  /** What chat `c` asks, to answer on a widget `chars` wide enough for that many letters of it: a tool through the chat's own
   * approval; a question, changes to look over, or a tool whose words would be cut, where the whole of it is. */
  private askOf(w: WidgetEl, c: WidgetChat, chars: number): Ask {
    const s = useApp.getState(), a = s.pendingApprovalByChat[c.id]?.[0], q = s.questionsByChat[c.id]?.[0], ch = staged.get(c.id)?.n ?? 0;
    const open = { text: q && !a ? "Answer it" : "Look at it", run: () => { markSeen(c.id); this.opts.open(c.id); } };
    if (!a) return { what: q ? q.questions[0]?.question ?? "A question for you" : ch ? reviewWord("changes", ch) : c.word, from: c.title, when: "", open };
    const said = approvalLine(a.name, a.arguments).replace("Wants to ", ""), what = said.charAt(0).toUpperCase() + said.slice(1), d = a.diff;
    const answer = (yes: boolean) => () => {
      const now = useApp.getState().pendingApprovalByChat[c.id]?.[0];
      // Only what it says, and not a press meant for the one before it that has just gone.
      if (!now || now.name !== a.name || now.arguments !== a.arguments) { w.drawn = ""; this.drawWidget(w); return; }
      if (performance.now() - w.asked > 400) useApp.getState().respondApproval(c.id, now.zoneId, yes).catch(reportError("Couldn't answer that"));
    };
    return { what, from: d && (d.added || d.removed) ? `${c.title}, +${d.added} -${d.removed}` : c.title, when: "", open, no: { text: "Deny", run: answer(false) }, ...(what.length <= chars && !what.endsWith("…") ? { yes: { text: "Approve", run: answer(true) } } : {}) };
  }

  /** Puts in what a widget shows now; the same as last time changes nothing on the page. */
  private drawWidget(w: WidgetEl) {
    const s = useApp.getState(), f = w.it.filter ?? {}, kind = w.it.kind, look = wornLook, touch = COARSE.matches;
    const names = { zone: zoneById(s, f.zone)?.name, project: s.projects.find((p) => p.id === f.project)?.name, goal: "" };
    let all: WidgetChat[] = [], count = "", lines: string[] = [], tone: CardState = "idle", empty = "", foot: Act | undefined;
    const face: Partial<WidgetWords> = {};
    const away = this.away && kind !== "spend";
    // How much of the card its list has, in screen px: under its head, its filter, and the line that says how many more (as styles.css sets them).
    const head = touch ? (look === "glance" ? 62 : 44) : { chat: 36, glance: 46, ledger: 34, colour: 42 }[look], tabs = kind === "chats" && w.lv === 2, picks = tabs && (w.more || !!(f.q || f.zone || f.project));
    const area = w.sh - head - (look === "ledger" ? 2 : 18) - (tabs && (look !== "glance" || picks || !!f.state) ? (touch ? 48 : look === "ledger" ? 31 : 34) : 0) - (picks ? (touch ? 52 : 34) : 0);
    const plain = w.lv === 1, row = plain ? (touch ? 44 : 30) : { chat: touch ? 44 : 32, glance: touch ? 52 : 49, ledger: touch ? 45 : 31, colour: touch ? 48 : 38 }[look];
    let used = 0;
    const fit = (n: number, size: number, more = 26) => (n * size <= area ? n : Math.max(1, Math.floor((area - more) / size)));
    if (away) empty = "On your computer";
    else if (kind === "chats" || kind === "needs") {
      all = widgetRows(kind === "needs" ? { state: "needs" } : f, this.widgetChats());
      count = String(all.length);
      if (kind === "needs") {
        if (all.length) tone = "needs"; else count = "";
        // Answered here where there is room for the words and the buttons; else only whose they are.
        // The heights are styles.css's: an ask, a second line of its words, and the rule between two.
        const rule = look === "ledger" ? 1 : 25;
        const size = { chat: touch ? 90 : 76, glance: touch ? 105 : 97, ledger: touch ? 111 : 77, colour: touch ? 98 : 84 }[look], line = { chat: 19, glance: 24, ledger: 18, colour: 23 }[look];
        const perLine = (w.sw - (look === "ledger" ? 135 : 36)) / { chat: 7.6, glance: 10.4, ledger: 7.2, colour: 9.4 }[look];
        if (all.length && w.lv > 0 && w.sw >= 210) {
          const asks: Ask[] = [];
          for (const c of all) {
            const a = this.askOf(w, c, Math.floor(perLine * 1.8)); // two lines of it
            used += size + (a.what.length > perLine ? line : 0) + (asks.length ? rule : 0);
            if (used + (asks.length + 1 < all.length && (asks.length || look === "chat" || look === "ledger") ? 26 : 0) > area) break;
            asks.push(a);
          }
          if (asks.length) face.asks = asks;
        }
      }
      empty = kind === "needs" ? "Nothing needs you" : f.q || f.zone || f.project || f.state ? "No chats like that" : "No chats yet";
    } else if (kind === "spend") {
      const v = spendNow();
      foot = { text: "Open Usage", run: () => { useApp.setState({ settingsTab: "usage" }); useApp.getState().openSettings(); } };
      if (!v) empty = "Reading today's use";
      else {
        const was = v.days.at(-2)!, asked = `${v.requests} request${v.requests === 1 ? "" : "s"} today`;
        face.big = v.priced ? money(v.total) : "$0.00";
        face.sub = v.priced && was > 0 ? `${money(Math.abs(v.total - was))} ${v.total < was ? "less" : "more"} than yesterday` : `${asked}${v.requests && !v.priced ? ", not priced" : ""}`;
        const now = new Date();
        face.days = v.days.map((n, i) => ({ v: n, money: money(n), name: new Date(now.getFullYear(), now.getMonth(), now.getDate() - (v.days.length - 1 - i)).toLocaleDateString(undefined, { weekday: "long" }) }));
        lines = [...(v.priced && was > 0 ? [asked] : []), ...v.zones.map((z) => `${z.name}\t${money(z.cost)}`)];
      }
    } else if (kind === "goals-week") {
      const v = weekFor(f.goal ?? "");
      foot = { text: f.goal ? "Open goal" : "Open Goals", run: () => openGoals(f.goal) };
      if (!v) empty = "Reading the week…";
      else {
        if (look === "ledger") count = String(v.finished + v.failed + v.open);
        face.facts = [{ name: "Finished", n: v.finished, s: "done" }, { name: "Still open", n: v.open, s: "working" }, ...(v.failed ? [{ name: "Failed", n: v.failed, s: "failed" }] : []), { name: "Ready for you", n: v.cardsWaiting, s: "needs" }];
        lines = weekLines(v).slice(1).filter((l) => !l.endsWith("waiting for you"));
      }
    } else if (kind === "goal") {
      const { g, gone, failed } = f.goal ? goalFor(f.goal) : { g: null, gone: true, failed: false };
      names.goal = g?.title ?? (gone ? "A goal" : "");
      if (f.goal && !gone) foot = { text: "Open goal", run: () => openGoals(f.goal!) };
      if (!g) empty = gone ? (f.goal ? "This goal was deleted" : "No goal picked") : failed ? "Couldn't load this goal" : "Reading the goal…";
      else {
        const n = g.items.length, inn = g.items.filter((i) => i.status === "merged" || i.status === "done").length, busy = g.status === "running" ? g.items.filter((i) => i.status === "working") : [], ready = g.cards.filter(cardOpen).length;
        tone = busy.length ? "working" : ready ? "needs" : "idle";
        face.chip = busy.length ? { state: "working", word: `${busy.length} working` } : ready ? { state: "needs", word: "Ready for you" } : { state: g.status === "done" ? "finished" : "idle", word: STATUS_LABEL[g.status] ?? g.status };
        const spent = `${money(g.spentUsd)}${g.capUsd != null ? ` of ${money(g.capUsd)}` : ""} spent`, look2 = ready ? `${ready} ready for your look` : "";
        if (n) {
          face.big = String(inn); face.of = `of ${n} done`; face.steps = { done: inn, working: busy.length, of: n };
          face.sub = busy.length ? `Now: ${busy.map((i) => i.title).join(", ")}` : look2 || (STATUS_LABEL[g.status] ?? g.status);
          if (look === "ledger") { // the steps themselves, from the last one finished on
            count = `${inn} / ${n}`;
            const room = Math.max(1, Math.floor((area - (plain ? 0 : 60)) / 31)), from = Math.max(0, Math.min(g.items.findIndex((i) => !finishedStatus(i.status)) - 1, n - room));
            face.items = g.items.slice(from, from + room).map((i, k) => ({ n: from + k + 1, title: i.title, ...(i.status === "working" ? { word: "Working", state: "working" as const } : i.status === "failed" ? { word: "Couldn't finish", state: "failed" as const } : { word: i.status === "skipped" ? "Skipped" : i.status === "pending" ? "Waiting" : "Done", state: "idle" as const }) }));
            if (busy.length) face.sub = look2; else if (!look2) face.sub = STATUS_LABEL[g.status] ?? g.status;
          } else if (busy.length && look2) lines.push(look2);
        } else { face.big = "No plan yet"; face.sub = look2 || (STATUS_LABEL[g.status] ?? g.status); }
        if (!plain) lines.push(spent);
      }
    } else empty = "This widget needs a newer app";
    if (look === "ledger") face.days = face.days?.slice(-Math.max(1, Math.floor((area - 66) / 28))); // whole rows only
    if (face.days) lines = lines.slice(0, Math.max(0, Math.floor((area - (look === "ledger" ? 66 + face.days.length * 28 : look === "glance" ? 180 : 150)) / (look === "ledger" ? 28 : 22)))); // the days before the smaller lines
    const title = widgetTitle(w.it, names);
    const shown = w.lv === 0 || face.asks ? [] : all.slice(0, fit(all.length, row)), more = w.lv > 0 ? all.length - (face.asks?.length ?? shown.length) : 0;
    const rows = shown.map((c) => ({ title: c.title, word: c.word, state: c.state, when: c.state === "locked" ? "" : whenWord(c.updatedAt), open: () => { markSeen(c.id); this.opts.open(c.id); } }));
    const words: WidgetWords = { kind, title, count, tone, rows, more, lines, empty, open: away ? undefined : foot, ...face };
    const sig = JSON.stringify([look, w.lv, Math.round(w.sw / 8), Math.round(w.sh / 8), words, shown.map((c) => c.id), f, picks]);
    if (sig === w.drawn) return;
    w.drawn = sig;
    const asks = JSON.stringify(words.asks ?? 0);
    if (asks !== w.el.dataset.asks) { w.el.dataset.asks = asks; w.asked = performance.now(); }
    w.el.style.setProperty("--row", `${row}px`);
    if (tabs) this.filterBar(w, picks); else if (w.bar) { w.bar.remove(); w.bar = null; w.head.querySelector(".mz-gc-funnel")?.remove(); }
    // A redraw keeps the keys where they were: on the same row or button, or the one now in its place.
    const at = [...w.list.querySelectorAll("button")].indexOf(document.activeElement as HTMLButtonElement);
    drawWidgetFace(w, w.lv, words, look);
    if (at >= 0) { const now = [...w.list.querySelectorAll("button")]; now[Math.min(at, now.length - 1)]?.focus({ preventScroll: true }); }
    this.probe.changed = true; this.probe.updates++;
  }

  /** A list widget's filter on it: the state, words in the name, a zone and a project. A change is saved into the item.
   * Made once; a redraw only sets what it shows, so the words box keeps the keys and a list you have open stays open. */
  private filterBar(w: WidgetEl, picks: boolean) {
    const s = useApp.getState(), f = w.it.filter ?? {};
    const set = (next: WidgetFilter) => { const clean = Object.fromEntries(Object.entries({ ...w.it.filter, ...next }).filter(([, v]) => v)) as WidgetFilter; this.opts.widget?.(w.it, clean); };
    const keys = (e: Event) => e.stopPropagation(); // typing here is not the board's shortcuts
    if (!w.bar) {
      const bar = (w.bar = el("div", "mz-wg-filter"));
      const states = el("div", "mz-wg-states"); states.setAttribute("role", "group"); states.setAttribute("aria-label", "Show");
      for (const [v, label] of [["", "All"], ["needs", "Needs you"], ["working", "Working"], ["done", "Done"]] as const) {
        const b = el("button", "mz-wg-chip", label); b.type = "button"; b.dataset.v = v;
        b.addEventListener("click", (ev) => { ev.stopPropagation(); set({ state: (v || undefined) as WidgetFilter["state"] }); });
        states.append(b);
      }
      const q = el("input", "mz-wg-q"); q.type = "search"; q.placeholder = "Words"; q.setAttribute("aria-label", "Words in the name");
      let t = 0;
      q.addEventListener("keydown", (e) => { keys(e); if (e.key === "Escape") q.blur(); if (e.key === "Enter") { window.clearTimeout(t); set({ q: q.value.trim() }); } });
      q.addEventListener("input", () => { window.clearTimeout(t); t = window.setTimeout(() => set({ q: q.value.trim() }), 500); });
      const pick = (label: string, k: "zone" | "project") => {
        const p = el("select", "mz-wg-pick"); p.setAttribute("aria-label", label); p.dataset.k = k;
        p.addEventListener("keydown", keys);
        p.addEventListener("change", () => set({ [k]: p.value || undefined }));
        return p;
      };
      const row = el("div", "mz-wg-picks");
      row.append(q, pick("Zone", "zone"), pick("Project", "project"));
      bar.append(states, row);
      w.el.insertBefore(bar, w.list);
      const more = el("button", "mz-gc-funnel"); more.type = "button"; more.innerHTML = mark('<path d="M2.5 3.5h11L9.4 8.6v4.6l-2.8-1.6v-3z"/>');
      more.addEventListener("click", (ev) => { ev.stopPropagation(); const { q: a, zone, project } = w.it.filter ?? {}; w.more = !(w.bar!.dataset.picks === "1"); if (!w.more && (a || zone || project)) set({ q: undefined, zone: undefined, project: undefined }); w.drawn = ""; this.drawWidget(w); if (w.more) q.focus({ preventScroll: true }); });
      w.head.append(more);
    }
    const bar = w.bar, more = w.head.querySelector<HTMLButtonElement>(".mz-gc-funnel")!;
    bar.dataset.picks = picks ? "1" : ""; bar.dataset.on = picks || f.state ? "1" : "";
    more.setAttribute("aria-expanded", String(picks)); more.title = picks ? "Show all, and put the search away" : "Search, zone and project"; more.setAttribute("aria-label", more.title);
    for (const b of bar.querySelectorAll<HTMLButtonElement>(".mz-wg-chip")) b.setAttribute("aria-pressed", String((f.state ?? "") === b.dataset.v));
    const q = bar.querySelector<HTMLInputElement>(".mz-wg-q")!;
    if (document.activeElement !== q && q.value !== (f.q ?? "")) q.value = f.q ?? "";
    for (const p of bar.querySelectorAll<HTMLSelectElement>(".mz-wg-pick")) {
      const k = p.dataset.k as "zone" | "project", list: { id: string; name: string }[] = k === "zone" ? s.zones : s.projects, any = k === "zone" ? "Any zone" : "Any project";
      const sig = list.map((o) => `${o.id}:${o.name}`).join("|");
      if (p.dataset.sig !== sig) { p.dataset.sig = sig; p.replaceChildren(new Option(any, ""), ...list.map((o) => new Option(o.name || "Untitled", o.id))); }
      const v = f[k] && list.some((o) => o.id === f[k]) ? f[k]! : "";
      if (p.value !== v) p.value = v;
    }
  }

  // ── Windows (step 7) ──

  /** A window's chat, its name or a lock changed: each window's head and picture are drawn again (the same draws nothing). */
  private winsChanged() {
    const s = useApp.getState(), seen = [s.chats, useChatLocks.getState().unlocked, goalVer];
    if (seen.every((v, i) => v === this.winSeen[i])) return;
    this.winSeen = seen;
    for (const w of this.wins.values()) if (w.lv >= 0) this.drawWin(w);
    for (const l of this.live) if (l.tab) { const w = this.wins.get(l.key); if (w) this.headLive(l, w.title.textContent || "Window", w.sub.textContent || "", "idle"); }
  }

  private makeWin(key: string, it: BoardWindow, z: number): WinEl {
    const e = el("div", "mz-gc mz-wn"), head = el("div", "mz-gc-head"), icon = el("span", "mz-wg-icon"), title = el("span", "mz-gc-title"), sub = el("span", "mz-wn-sub"), pic = el("div", "mz-wn-pic");
    icon.setAttribute("aria-hidden", "true");
    const open = el("button", "mz-gc-open"); open.type = "button"; open.title = "Open beside the board"; open.setAttribute("aria-label", "Open beside the board");
    open.innerHTML = OPEN_ICON;
    const w: WinEl = { key, it, z, el: e, title, sub, pic, L: null, lv: -1, sw: 0, sh: 0, covered: false, drawn: "", shot: -1 };
    open.addEventListener("click", (ev) => { ev.stopPropagation(); if (this.canShow(w.it)) this.opts.openTab?.(w.it.tab, w.it.chat ?? ""); });
    head.append(icon, title, sub, open);
    pic.inert = true; pic.setAttribute("aria-hidden", "true");
    e.append(head, pic);
    e.style.zIndex = String(z);
    e.style.display = "none"; // until it is placed near the view
    e.setAttribute("role", "img");
    e.dataset.tone = "idle";
    return w;
  }

  /** Why window `it` can't be shown here, or "" when it can: a tab this app doesn't know, its chat gone or locked, a phone away. */
  private winBlock(it: BoardWindow): string {
    if (!windowOf(it.tab)) return "This window needs a newer app";
    if (this.away) return "On your computer";
    const chat = windowChat(it);
    if (!chat) return "";
    const s = useApp.getState(), row = s.chats.find((c) => c.id === chat);
    if (!row) return s.chats.length ? "Its chat was deleted" : "";
    return isLockedNow(s.chats, chat, useChatLocks.getState().unlocked) ? "Locked chat" : "";
  }
  private canShow(it: BoardWindow) { return !this.winBlock(it); }

  /** Each window over the board in the current layer; its picture is scaled to fit (no layout), its head drawn again when its size moved much. */
  private placeWins(where?: (it: BoardItem) => BoardItem) {
    const L = this.L;
    if (!L) return;
    for (const w of this.wins.values()) {
      if (w.L !== L) { L.el.append(w.el); w.L = L; }
      const st = w.el.style, { sx, sy, sw, sh, near, S, at } = this.spot(w.el, (where ? where(w.it) : w.it) as BoardWindow, w.lv === -1);
      if (!near) { if (w.lv !== -1) { st.display = "none"; w.lv = -1; } continue; }
      st.display = "";
      st.transform = at(sx, sy);
      st.width = `${Math.round(sw)}px`; st.height = `${Math.round(sh)}px`;
      st.borderRadius = `${Math.min(LOOK_RADIUS[wornLook] * S.z, sw / 4, sh / 4).toFixed(1)}px`;
      const lv = sw < 90 || sh < 70 ? 0 : 1; // far out a picture; only a speck is just its name
      if (lv !== w.lv || Math.abs(sw - w.sw) > 4 || Math.abs(sh - w.sh) > 4) {
        w.lv = lv; w.el.dataset.lv = String(lv); w.sw = sw; w.sh = sh;
        if ((sw < 260) !== ("small" in w.el.dataset)) { if (sw < 260) w.el.dataset.small = ""; else delete w.el.dataset.small; } // small: a thin head, the picture takes the room
        this.drawWin(w);
      }
      this.probe.changed = true;
    }
  }

  /** Puts in a window's name, and its picture (or what stands for one); the same as last time changes nothing on the page. */
  private drawWin(w: WinEl) {
    const s = useApp.getState(), kind = windowOf(w.it.tab), chat = windowChat(w.it), block = this.winBlock(w.it);
    const goal = kind?.kind === "goal" ? goalFor(w.it.tab.slice(5)).g : null;
    const title = !kind ? "Window" : kind.kind === "goal" ? goal?.title || "Goal" : kind.name;
    const sub = block === "Locked chat" ? "" : chat ? s.chats.find((c) => c.id === chat)?.title || "" : "";
    const icon = windowIcon(w.it.tab);
    const pic = block ? null : pictures.get(picKey(w.it)) ?? null;
    const sig = JSON.stringify([w.lv, title, sub, icon, block, pic?.at ?? 0]);
    if (sig !== w.drawn) {
      w.drawn = sig;
      if (w.el.dataset.icon !== icon) { w.el.dataset.icon = icon; (w.el.querySelector(".mz-wg-icon") as HTMLElement).innerHTML = mark(WINDOW_ICON[icon]!); }
      if (w.title.textContent !== title) w.title.textContent = title;
      if (w.sub.textContent !== sub) w.sub.textContent = sub;
      w.el.dataset.state = block === "Locked chat" ? "locked" : block ? "gone" : "idle";
      w.el.setAttribute("aria-label", `${title}${sub ? `, ${sub}` : ""}: ${block || (pic ? "a picture of it; zoom in or click to use it" : "zoom in or click to use it")}`);
      if (w.lv === 0) { if (w.pic.childElementCount) w.pic.replaceChildren(); w.shot = -1; }
      else if (pic) {
        if (w.shot !== pic.at) {
          const c = pic.el.cloneNode(true) as HTMLElement;
          c.className = `${c.className} mz-wn-shot`; c.style.width = `${pic.w}px`; c.style.height = `${pic.h}px`;
          w.pic.replaceChildren(c);
          w.shot = pic.at;
          for (const e of [c, ...c.querySelectorAll<HTMLElement>("[data-st], [data-sl]")]) { if (e.dataset.st) e.scrollTop = +e.dataset.st; if (e.dataset.sl) e.scrollLeft = +e.dataset.sl; } // where it was scrolled
        }
      } else {
        const m = el("div", "mz-wn-empty"), i = el("span", "mz-wn-mark");
        i.innerHTML = `<svg viewBox="0 0 16 16" width="28" height="28" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round">${WINDOW_ICON[icon]}</svg>`;
        m.append(i, el("span", "", block || "Zoom in or click to use it"));
        w.pic.replaceChildren(m);
        w.shot = -1;
      }
      this.probe.changed = true; this.probe.updates++;
    }
    const shot = w.pic.firstElementChild as HTMLElement | null;
    if (pic && shot?.classList.contains("mz-wn-shot")) { // the picture, scaled to the card: a transform, never a layout
      const k = Math.max(0.01, (w.sw - 2) / pic.w).toFixed(4), tf = `scale(${k})`;
      if (shot.style.transform !== tf) shot.style.transform = tf;
    }
  }

  /** Windows in sight at reading size become real, nearest the middle first, in the places `gridLiveWindows` leaves. */
  private ripenWins() {
    const V = this.V;
    if (!V || !this.wins.size) return;
    const want: { key: string; d: number }[] = [];
    for (const w of this.wins.values()) {
      const it = w.it, sx = V.x + it.x * V.z, sy = V.y + it.y * V.z, sw = it.w * V.z, sh = it.h * V.z;
      if (sw >= READ_MIN[0] && sh >= READ_MIN[1] && sx < this.W && sy < this.H && sx + sw > 0 && sy + sh > 0 && this.canShow(it)) want.push({ key: w.key, d: Math.hypot(sx + sw / 2 - this.W / 2, sy + sh / 2 - this.H / 2) });
    }
    if (!want.length) return;
    const { add, drop } = ripen(this.live, this.entered, want.sort((a, b) => a.d - b.d).map((x) => x.key), this.maxLive());
    if (!add.length) return;
    if (this.camera && add.includes(this.camera.l.key)) this.stopCamera(); // it is about to be the real thing
    for (const l of drop) this.dropLive(l);
    for (const key of add) { const w = this.wins.get(key)!, l = this.makeLive(key, w.it.chat ?? "", w.it.tab, w.title.textContent || "Window", w.sub.textContent || "", "idle"); this.live.splice(this.entered ? 1 : 0, 0, l); }
    this.liveMoved = true; this.placeLive(true); this.emitLive();
  }

  private maxLive() { return Math.max(1, Math.min(8, Math.round(useApp.getState().appSettings.gridLiveWindows ?? LIVE_DEFAULT))); }

  /**
   * A window near the view with no picture yet is drawn once, out of sight, and its picture taken a moment later: one at a
   * time, nearest the middle first, only while the board is still. It is never usable and goes once the picture is taken,
   * so it isn't one of the `gridLiveWindows` real ones (with all four real, the rest would otherwise wait with no picture).
   */
  private shootNext() {
    const V = this.V;
    if (this.camera || !V) return;
    const mid = (x: WinEl) => Math.hypot(V.x + (x.it.x + x.it.w / 2) * V.z - this.W / 2, V.y + (x.it.y + x.it.h / 2) * V.z - this.H / 2);
    const w = [...this.wins.values()].filter((x) => x.lv >= 1 && !x.covered && !pictures.has(picKey(x.it)) && this.canShow(x.it) && !this.live.some((l) => l.key === x.key)).sort((a, b) => mid(a) - mid(b))[0];
    if (!w) return;
    const l = this.makeLive(w.key, w.it.chat ?? "", w.it.tab, "", "", "idle");
    l.snap = true; l.mounted = true; l.el.dataset.snap = "1";
    l.el.style.width = `${Math.round(w.it.w)}px`; l.el.style.height = `${Math.round(w.it.h)}px`;
    this.camera = { l, timer: window.setTimeout(() => {
      const c = this.camera;
      if (!c || c.l !== l) return;
      pictures.set(picKey(w.it), snapshot(l.body, l.body.clientWidth || w.it.w, l.body.clientHeight || w.it.h - 34));
      this.stopCamera();
      for (const x of this.wins.values()) if (picKey(x.it) === picKey(w.it) && x.lv >= 0) this.drawWin(x);
      this.kick(); // and the next one
    }, 1500) };
    this.emitLive();
  }
  private stopCamera() {
    const c = this.camera;
    if (!c) return;
    window.clearTimeout(c.timer);
    this.camera = null;
    c.l.el.remove();
    this.emitLive();
  }
  /** The picture of real window `l` as it shows now, for its still card and every other board's. */
  private keepPicture(l: Live) {
    const w = this.wins.get(l.key);
    if (!w || !l.mounted || !l.tab || !l.body.isConnected) return;
    pictures.set(picKey(w.it), snapshot(l.body, l.body.clientWidth, l.body.clientHeight));
  }

  private beats = 0; private beatAt = 0;
  private calm = window.matchMedia("(prefers-reduced-motion: reduce)");
  /**
   * What moves in the cards (dots, runs of light, spinners, the ring) is moved on here, eight times a second, while the view is
   * still: a CSS animation that runs costs every frame the screen draws, 240 a second on a fast one, and even a paused one is
   * found and styled again at each step. So the common ones are moved by hand (turn), and where a card is drawn anyway they go
   * with that frame. It stops when nothing on the board moves, and beats half as often behind another window.
   */
  private beat = () => {
    const now = performance.now(), a = appActivity();
    if (a.hidden) { this.hush(); return; } // starts again with the next frame drawn
    if (now - this.moved <= SETTLE_MS || now - this.beatAt < (a.focused ? 1 : 2) * BEAT_MS - 10) return;
    this.step(now);
  };
  private step(now: number) {
    this.beatAt = now;
    let any = false, rare = false;
    const V = this.V!, calm = this.calm.matches;
    for (const c of this.cards.values()) {
      if (c.lv < 0) continue;
      if (c.state === "needs") rare = true;
      const spins = c.el.getElementsByClassName("animate-spin");
      if (c.state !== "working" && !spins.length) continue;
      any = true;
      if (calm || c.covered || !this.box(c.it, V).seen) continue;
      if (c.state === "working") {
        this.turn(c.run, RUN, 1600, now);
        if (c.el.dataset.deep !== "1") { // close up the chat under it moves already
          const dots = c.chip.getElementsByTagName("i");
          for (let i = 0; i < dots.length; i++) { const o = dotGlow(now / 1200 - i / 8).toFixed(2); if (dots[i]!.style.opacity !== o) dots[i]!.style.opacity = o; }
        }
      }
      for (const s of spins) this.turn(s, SPIN, 1000, now);
    }
    // The few that move seldom (a ring) are CSS animations held still by the style sheet. Never asks one for its
    // state or time: each such question lays the page out again.
    if (rare) for (const a of this.host.getAnimations({ subtree: true })) {
      if (!("animationName" in a) || !(a.effect as KeyframeEffect).target?.closest(".mz-gc")) continue;
      any = true;
      let t = this.born.get(a);
      if (t === undefined) this.born.set(a, (t = now));
      a.currentTime = now - t;
    }
    if (!any) this.hush();
  }
  /** Puts `e` where its motion `frames` has it at `now`: an animation that never plays, only told its time, so the browser moves the layer it already has. */
  private turn(e: Element, frames: Keyframe[], ms: number, now: number) {
    let a = this.turns.get(e);
    if (!a) { this.turns.set(e, (a = e.animate(frames, { duration: ms, iterations: Infinity }))); a.pause(); }
    a.currentTime = now % ms;
  }
  private turns = new WeakMap<Element, Animation>();
  private born = new WeakMap<Animation, number>();
  private hush() { window.clearInterval(this.beats); this.beats = 0; }

  /**
   * Looks again in `ms` with no frame asked for: at rest a card is drawn from a timer and shows in the one frame that follows.
   * Asked for a frame first, each draw cost three (one to draw in, one that showed it, one that found nothing to do).
   */
  private wake(ms: number) {
    window.clearTimeout(this.timer);
    this.timer = window.setTimeout(() => { this.timer = 0; if (!this.raf && !this.asleep) this.frame(performance.now()); }, ms);
  }

  private kick() {
    if (this.raf || this.asleep) return;
    window.clearTimeout(this.timer); this.timer = 0;
    this.raf = requestAnimationFrame(this.frame);
  }

  private frame = (t: number) => {
    this.raf = 0;
    if (this.asleep || !this.V || appActivity().hidden) return; // nobody sees it: picked up when the window shows again
    const still = t - this.moved > SETTLE_MS, every = 1000 / Math.max(1, Math.min(60, useApp.getState().appSettings.gridCardUpdatesPerSecond ?? 4));
    this.beats ||= window.setInterval(this.beat, BEAT_MS);
    if (this.drew) { this.drew = false; this.kick(); return; } // the chat handed to React a frame ago is laid out in this one: nothing else beside it
    if (still && this.liveMoved) this.placeLive(true);
    if (still && this.aim) { this.aim = null; this.early.clear(); }
    if (still && this.L && !same(this.laid, this.V)) {
      // Laid out again for this view: at a new zoom each card in its turn (rezoom); after a pan
      // the layer stays slid where the view went (its cards keep their places in it), and only what came near or went
      // far is laid out.
      const zoomed = this.L.S.z !== this.V.z || this.W !== this.lastW || this.H !== this.lastH;
      if (zoomed) this.rezoom();
      this.laid = { ...this.V };
      this.lastW = this.W; this.lastH = this.H;
      const mid = (c: Card) => { const b = this.box(c.it, this.L!.S); return Math.hypot(b.sx + b.sw / 2 - this.W / 2, b.sy + b.sh / 2 - this.H / 2); };
      // After a pan, a card already in this layer keeps its place; one not yet in it (new) goes in.
      this.todo = [...this.cards.values()].filter((c) => zoomed || c.L !== this.L || (c.lv !== -1 && c.S?.z !== this.L!.S.z) || this.box(c.it, this.L!.S).near !== c.near).sort((a, b) => mid(a) - mid(b));
      this.frameBadges(this.needsList());
      this.placeFrames();
      this.wantRipe = true;
    }
    if (still && this.wantRipe) { this.wantRipe = false; this.ripenWins(); }
    if ((still || this.aim) && this.todo.length) {
      // One card a frame, nearest first; a few more when they are far (only a name), which cost next to nothing.
      for (let n = 0; this.todo.length && n < 4;) { const c = this.todo.shift()!; this.place(c); n += c.lv >= 1 ? 4 : 1; }
      if (!this.todo.length) this.frameBadges(this.needsList());
    } else if (!still && this.aim) { // what was read meanwhile for what is laid out ahead
      for (const c of this.dirty) if (this.early.has(c.el)) { this.draw(c); break; }
      if (this.wDirty && t >= this.wAt + every) { this.wDirty = false; this.wAt = t; for (const w of this.widgets.values()) if (this.early.has(w.el)) this.drawWidget(w); else this.wDirty = true; }
    } else if (still) {
      // New words: one card a frame, each at most `gridCardUpdatesPerSecond` times a second.
      let next = Infinity, writing = 0;
      for (const c of this.cards.values()) if (c.thread && c.wasWorking && c.lv === 2) writing++;
      const everyThread = Math.max(every, (1000 * writing) / THREAD_DRAWS);
      if (this.wDirty) { // the widgets, all at once, at most as often as a card
        const due = this.wAt + every;
        if (due <= t) { this.wDirty = false; this.wAt = t; for (const w of this.widgets.values()) if (w.lv >= 0) this.drawWidget(w); }
        else next = due;
      }
      for (const c of this.dirty) {
        if (c.lv < 0 || !c.L) { this.dirty.delete(c); continue; } // drawn when it is laid out
        const deep = c.thread && c.wasWorking && c.lv === 2;
        const due = c.at + (!deep ? every : this.box(c.it, this.V).seen ? everyThread : Math.max(everyThread, UNSEEN_MS));
        if (due <= t && !(deep && t < this.lastDeep + THREAD_GAP_MS - 1)) { this.draw(c, true); next = 0; break; }
        next = Math.min(next, deep ? Math.max(due, this.lastDeep + THREAD_GAP_MS) : due);
      }
      // A chat close up that is working, with no new words (a tool runs): once a second, for the time it has taken.
      if (next > 0) for (const c of this.cards.values()) {
        if (!c.thread || !c.wasWorking || c.covered || c.lv !== 2 || !this.box(c.it, this.L!.S).seen) continue;
        const due = c.at + 1000;
        if (due <= t) { this.draw(c, true); next = 0; break; }
        next = Math.min(next, due);
      }
      if (next === 0) { this.drew = false; if (t - this.beatAt > BEAT_MS * 0.8) this.step(t); this.wake(DRAW_GAP_MS); return; }
      if (next < Infinity) { this.wake(next - t); return; }
    }
    if (!still || this.todo.length || ((this.dirty.size || this.wDirty) && !this.timer)) this.kick();
    else if (this.wins.size && !this.camera) this.shootNext(); // the board is still: a window with no picture yet gets one
  };
  private wantRipe = false;
  private drew = false;
  /** When a card was last drawn. */
  private last = 0; private lastDeep = 0;
  private lastW = 0; private lastH = 0;
  private laid: View | null = null;

  // ── The real chat in a card ──

  /** Into card `key`: its real chat, ready and taking the keys. False when it has no chat to show (a guest's box, deleted). */
  enter(key: string): boolean {
    const c = this.cards.get(key), w = c ? null : this.wins.get(key);
    if (w ? !this.canShow(w.it) : !c || !c.it.chat || c.state === "gone" || c.state === "private") return false;
    if (this.camera?.l.key === key) this.stopCamera();
    let l = this.live.find((x) => x.key === key);
    if (!l) l = c ? this.makeLive(key, c.it.chat, undefined, c.title.textContent || "Chat", c.chip.textContent || "", c.state) : this.makeLive(key, w!.it.chat ?? "", w!.it.tab, w!.title.textContent || "Window", w!.sub.textContent || "", "idle");
    if (c) l.el.querySelector<HTMLElement>(".mz-gc-dot")!.style.background = c.dot.style.background;
    this.live = [l, ...this.live.filter((x) => x !== l)];
    for (const old of this.live.slice(this.maxLive())) this.dropLive(old);
    this.setIn(l);
    if (c) markSeen(c.it.chat);
    this.emitLive();
    this.liveMoved = true; this.placeLive(true);
    this.focusIn(l, 90); // through the glide up to reading size
    return true;
  }
  /** The card of chat `chat` is about to be put on the board: go into it once it is there (`opts.into`). */
  enterSoon(chat: string) { this.soon = chat; }
  /** Gives the keys back to the board; its chat stays ready. True if you were in one. */
  exit(): boolean { if (!this.entered) return false; this.setIn(null); return true; }
  /** The key of the card you are in, if any. */
  get inKey(): string | null { return this.entered?.key ?? null; }
  /** The board items whose real chat is showing now (ink over them is drawn faded). */
  liveItems(): Set<BoardItem> {
    const out = new Set<BoardItem>();
    for (const l of this.live) if (l.shown) { const c = this.cards.get(l.key) ?? this.wins.get(l.key); if (c) out.add(c.it); }
    return out;
  }
  /** The key of card item `it` (a chat card or a window) on this board. */
  keyOf(it: BoardItem): string | null {
    for (const c of this.cards.values()) if (c.it === it) return c.key;
    if (it.t === "window") for (const w of this.wins.values()) if (w.it === it) return w.key;
    return null;
  }
  /** Puts the card back to a still card: its real chat goes. */
  close(key: string) { const l = this.live.find((x) => x.key === key); if (!l) return; const was = l === this.entered; this.dropLive(l); this.emitLive(); if (was) this.opts.left?.(); }
  /** Whether a window can be used here (a tab this app shows, its chat there and unlocked), and what to say when it can't. */
  windowBlock(it: BoardItem): string { return it.t === "window" ? this.winBlock(it) : ""; }

  private setIn(l: Live | null) {
    if (this.entered === l) return;
    if (this.entered) delete this.entered.el.dataset.in;
    this.entered = l;
    if (l) l.el.dataset.in = "1";
  }

  /** The composer, once the chat is drawn (a few frames after it is first made ready). */
  private focusIn(l: Live, tries: number) {
    requestAnimationFrame(() => {
      if (this.entered !== l) return;
      const f = l.body.querySelector<HTMLElement>("textarea, input:not([type=hidden]), [contenteditable=true]");
      if (f && l.shown) f.focus({ preventScroll: true });
      else if (tries > 0) this.focusIn(l, tries - 1);
      else if (l.tab && l.shown) l.el.focus({ preventScroll: true }); // a window with nothing to type in: the keys are its, not the board's
    });
  }

  /** Two fingers on a chat or a review card move the board, never the chat or the page. */
  private twoFingers = (e: TouchEvent) => {
    if (e.touches.length < 2) { this.pinch = null; return; }
    e.preventDefault();
    const r = this.host.getBoundingClientRect(), a = e.touches[0]!, b = e.touches[1]!;
    const cx = (a.clientX + b.clientX) / 2 - r.left, cy = (a.clientY + b.clientY) / 2 - r.top, d = Math.max(1, Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY));
    const start = !this.pinch;
    if (start) this.pinch = { d, cx, cy };
    const p = this.pinch!;
    this.opts.pinch?.(p.cx, p.cy, cx, cy, d / p.d, start);
  };

  private makeLive(key: string, chat: string, tab: string | undefined, title0: string, word0: string, state0: string): Live {
    if (!this.liveHost) {
      const h = (this.liveHost = el("div", "mz-gc-live-host"));
      this.host.append(h);
      h.addEventListener("wheel", (e) => { if (e.ctrlKey || e.metaKey) { e.preventDefault(); this.opts.wheel?.(e); } }, { passive: false });
      for (const t of ["touchstart", "touchmove", "touchend", "touchcancel"] as const) h.addEventListener(t, this.twoFingers, { passive: false });
    }
    const e = el("div", "mz-gc-live"), head = el("div", "mz-gc-live-head"), dot = el("span", tab ? "mz-wg-icon" : "mz-gc-dot"), title = el("span", "mz-gc-title"), word = el("span", tab ? "mz-gc-live-word" : "mz-gc-chip");
    const btn = (label: string, svg: string, run: () => void) => {
      const b = el("button", "mz-gc-open"); b.type = "button"; b.title = label; b.setAttribute("aria-label", label); b.innerHTML = svg;
      b.addEventListener("click", (ev) => { ev.stopPropagation(); run(); });
      return b;
    };
    if (tab) { dot.innerHTML = mark(WINDOW_ICON[windowIcon(tab)]!); dot.setAttribute("aria-hidden", "true"); } // the same head as its picture's
    head.append(dot, title, word,
      btn("Open beside the board", OPEN_ICON, () => { if (tab) { this.opts.openTab?.(tab, chat); return; } markSeen(chat); this.opts.open(chat); }),
      btn(tab ? "Back to a picture (Esc gives the keys back)" : "Back to a card (Esc gives the keys back)", '<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>', () => this.close(key)));
    const body = el("div", "mz-gc-live-body");
    e.append(head, body);
    e.dataset.shown = "0";
    e.setAttribute("role", "region");
    e.addEventListener("focusin", () => { if (this.entered !== l) this.setIn(l); }); // Tab into it: the keys follow
    const l: Live = { key, chat, tab, el: e, title, word, body, lw: 0, lh: 0, shown: false, state: "", mounted: false };
    if (tab) { e.dataset.tab = "1"; e.tabIndex = -1; }
    this.headLive(l, title0, word0, state0);
    this.liveHost.append(e);
    return l;
  }

  private headLive(l: Live, title: string, word: string, state: string) {
    if (l.title.textContent !== title) { l.title.textContent = title; l.el.setAttribute("aria-label", l.tab ? `Window: ${title}` : `Chat: ${title}`); }
    if (!l.tab) drawChip(l.word, state as CardState, chipWord(state as CardState, word)); // the still card's own strip: nothing jumps as you go in
    else if (l.word.textContent !== word) l.word.textContent = word;
    if (l.state !== state) {
      l.state = state; l.el.dataset.state = l.el.dataset.tone = state;
    }
  }

  private dropLive(l: Live) {
    if (l.shown) this.keepPicture(l); // as it was when it stopped being real
    this.live = this.live.filter((x) => x !== l);
    if (this.entered === l) this.entered = null;
    l.el.remove();
    const c = this.cards.get(l.key), w = c ? null : this.wins.get(l.key);
    if (c?.covered) { c.covered = false; c.el.style.visibility = ""; c.want = true; this.dirty.add(c); this.kick(); }
    if (w) { w.covered = false; w.el.style.visibility = ""; if (w.lv >= 0) this.drawWin(w); }
  }

  /** Only chats that have been on screen are put in: one made while hidden would measure its text box at no width. */
  private emitLive() { this.opts.live?.([...this.live.filter((l) => l.mounted), ...(this.camera ? [this.camera.l] : [])].map((l) => ({ key: l.key, chat: l.chat, tab: l.tab, body: l.body }))); }

  /**
   * Puts each ready chat over its card in the current view. While the view moves it slides and scales as a picture; once
   * still (`still`), it is laid out at its size on screen, letters at reading size. Too small to read, or out of sight: the
   * still card shows instead (the chat keeps its place and scroll, unseen), and the keys go back to the board.
   */
  private placeLive(still: boolean) {
    const V = this.V;
    if (!V) return;
    let left = false, scaled = false, mount = false, dropped = false;
    for (const l of [...this.live]) {
      const c = this.cards.get(l.key), win = c ? null : this.wins.get(l.key);
      if (!c && !win) continue;
      const it = this.held.get(l.key) ?? (c ?? win!).it, held = this.held.has(l.key);
      let sx = V.x + it.x * V.z, sy = V.y + it.y * V.z, sw = it.w * V.z, sh = it.h * V.z;
      const show = sw >= READ_MIN[0] && sh >= READ_MIN[1] && sx < this.W && sy < this.H && sx + sw > 0 && sy + sh > 0;
      if (show !== l.shown) {
        if (!show && win) this.keepPicture(l); // the picture it leaves behind is what it showed just now
        l.shown = show; l.el.dataset.shown = show ? "1" : "0"; this.revSig = ""; queueMicrotask(() => this.syncReviews());
        const u = (c ?? win)!;
        u.covered = show; u.el.style.visibility = show ? "hidden" : "";
        if (!show) {
          if (l === this.entered) { this.setIn(null); left = true; } // zoomed out of reading size: the keys go back
          if (c) { c.want = true; this.dirty.add(c); this.kick(); }
          else { this.dropLive(l); dropped = true; continue; } // a window out of sight is its picture: its place goes to another
        }
      }
      if (!show) continue; // (a card just clicked into may still be gliding up to reading size)
      if (!l.mounted) { l.mounted = mount = true; }
      const s = l.el.style, skew = l.lw > 0 && Math.abs(sw / sh - l.lw / l.lh) > 0.005;
      let tf: string;
      if (still || held || skew || !l.lw || Math.abs(sw - l.lw) < 0.5) {
        [sx, sy, sw, sh] = [Math.round(sx), Math.round(sy), Math.round(sw), Math.round(sh)];
        if (sw !== l.lw || sh !== l.lh) { s.width = `${sw}px`; s.height = `${sh}px`; l.lw = sw; l.lh = sh; s.borderRadius = `${Math.min((win ? LOOK_RADIUS[wornLook] : CARD_RADIUS) * V.z, sw / 4, sh / 4).toFixed(1)}px`; }
        tf = `translate(${sx}px,${sy}px)`;
      } else { tf = `translate(${sx}px,${sy}px) scale(${(sw / l.lw).toFixed(4)})`; scaled = true; } // a picture of itself until the view is still
      if (s.transform !== tf) s.transform = tf;
    }
    this.liveMoved = scaled;
    if (scaled) this.kick();
    if (mount || dropped) this.emitLive();
    if (dropped) this.wantRipe = true;
    if (left) this.opts.left?.();
  }

  private needsList(): Needing[] { return [...this.cards.values()].filter((c) => c.state === "needs").map((c) => ({ key: c.key, chat: c.it.chat, x: c.it.x, y: c.it.y, w: c.it.w, h: c.it.h })); }
}

/** Chat card `it` with its name, state and the end of its chat that fits, for an export that includes the chats. */
export function dressCard(it: BoardChat): BoardChat {
  const s = useApp.getState(), row = s.chats.find((c) => c.id === it.chat), st = s.streamingByChat[it.chat] ?? null;
  const locked = !!row && isLockedNow(s.chats, it.chat, useChatLocks.getState().unlocked);
  const { word } = stateOf(it.chat, { exists: !!row, locked, streaming: st, approvals: s.pendingApprovalByChat[it.chat]?.length ?? 0, questions: s.questionsByChat[it.chat]?.length ?? 0, unseen: false });
  if (!row || locked) return { ...it, title: row ? row.title || "Untitled chat" : "Deleted chat", state: word };
  // Close up a card holds the chat's messages, further out only its last words: whichever was read.
  const msgs = tails.peek(it.chat)?.messages?.map((m) => ({ role: m.role, text: m.text })) ?? (newest.peek(it.chat) ?? []).flatMap((m) => (m.role === "user" || m.role === "assistant" ? [{ role: m.role, text: textOf(m) }] : [])).filter((m) => m.text);
  if (st?.content) msgs.push({ role: "assistant", text: st.content });
  const words = tailOf(msgs, charsFor(it.w, it.h)).map((b) => (b.k === "you" ? `You: ${b.s}` : b.k === "li" ? `• ${b.s}` : b.s)).join("\n");
  return { ...it, title: row.title || "Untitled chat", state: word, words };
}
