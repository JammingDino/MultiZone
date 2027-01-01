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
import { readAskedBefore } from "@/lib/askedBefore";
import { goneChats, liveProjects } from "@/lib/archive";
import { planWaits } from "@/lib/homeFeed";
import { cardScale, useApp, type StreamingState, type ThemePrefs } from "@/store/app";
import { BOARD_PHONE_QUERY, phoneNow } from "@/lib/mobileLayout";
import { isLockedNow, useChatLocks } from "@/lib/chatLock";
import * as api from "@/lib/tauri";
import { isNotFound } from "@/lib/goneIsDone";
import { bounds, rowsOf, type View } from "@/lib/board";
import { isPlace } from "@/lib/boardPlaces";
import type { BoardAuto, BoardChat, BoardGoal, BoardItem, BoardNotebook, BoardWidget, BoardWindow, Chat, Message, StagedEdit, Trigger, TriggerInput, TriggerRun, WidgetFilter } from "@/lib/types";
import { ChatReads, askReach, usedBox, CARD_RADIUS, GOAL_HEAD, LIVE_DEFAULT, NEEDS_MIN, READ_MIN, reviewPlaces, reviewReads, reviewWord, namesBeside, roomUnder, through, type ReviewKind, charsFor, chipWord, finishedStatus, plannedCount, gistOf, farTall, goalLayout, goalLines, inSight, isFar, joinRows, levelOf, localDay, money, spendDays, spendToday, stateOf, subState, tailOf, waitingSize, whenWord, widgetRows, sameWidgets, widgetTitle, windowChat, windowOf, winPicturesToDrop, ripen, type CardState, type ItemStatus, type WidgetChat } from "@/lib/gridCards";
import { askedOf, onePress, wantsTo } from "@/components/Message/visuals/families";
import { LOOK_RADIUS, lookOf, paletteOf, wearTheme, wornLook } from "@/lib/gridTheme";
import { reportError } from "@/lib/reportError";
import { reuseRows } from "@/lib/byId";
import { textOf } from "@/lib/grouping";
import { appActivity, onAppActivity, whenSeen } from "@/lib/appActivity";
import { onNewDay } from "@/lib/today";
import { noonOf } from "@/lib/usagePace";
import { WIDGET_ICON, drawChip, drawFace, drawFar, drawWidgetFace, el, makeFace, makeWidgetFace, mark, type Act, type Ask, type Face, type FarWords, type WidgetFace, type WidgetWords } from "./cardFace";
import { threadIn } from "./CardThread";
import { STATUS, busy, gist, isRec, lasts, lengthOf, noTranscriber, tierOf, writtenUp } from "@/lib/notebookCard";
import { noteOf, noteWatch, seenNote } from "@/lib/notebooks";
import { pageRecs } from "@/lib/notebookRec";
import type { NoteHandle } from "./notebook/card";
import { HEAD as FLOW_HEAD, NODE, anchor, fromTrigger, nameOf, places } from "./flow/model";
import { didOf, isResting } from "./flow/run";
import { APPROVAL_ATTR } from "@/lib/approvalHere";
import { leftOf } from "@/lib/approvalClock";
import { cardOpen, doneWord, goalStatus, goalTone, waitsForYou, noPlan, nothingDone, readyWord, weekLines, costText, goalSpent, limitMisses, type GoalCard, type GoalDetail, type WeekSummary } from "@/lib/goals";
import { phoneStandalone } from "@/lib/remote/phone";
import { openGoals } from "@/components/Goals/openGoals";
import { zoneById } from "@/lib/zoneById";

import { cut } from "@/lib/scripts";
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
interface GoalEl { key: string; it: BoardGoal; z: number; el: HTMLDivElement; L: Layer | null; drawn: string; /** Too far out for its cards: its summary stands for them, and they are put away. */ far: boolean }
type Box = { x: number; y: number; w: number; h: number };
/** An automation frame over the board (step 8): its name far out; nearer, the board puts the flow editor (flow/canvas.tsx)
 * into `body`, which is scaled by `zoom.z` (told as the frame is laid out, never on the way there). */
export interface FlowHost { key: string; it: BoardAuto; body: HTMLDivElement; zoom: { z: number; sub: (f: () => void) => () => void } }
interface AutoEl { key: string; it: BoardAuto; z: number; el: HTMLDivElement; head: HTMLDivElement; L: Layer | null; drawn: string; on: boolean; host: FlowHost; told: Set<() => void> }
/** A meeting notebook over the board (docs/NOTEBOOK.md): its name and strip far out; nearer, the board puts the notebook itself
 * (notebook/card.tsx) into `body`, told how big it is on screen as it is laid out, never on the way there. */
export interface NoteHost { key: string; it: BoardNotebook; body: HTMLDivElement; size: { now: { w: number; h: number; tier: 0 | 1 | 2 }; sub: (f: () => void) => () => void }; has: { current: NoteHandle | null } }
interface NoteEl { key: string; it: BoardNotebook; z: number; el: HTMLDivElement; L: Layer | null; drawn: string; on: boolean; host: NoteHost; told: Set<() => void>; hidden: boolean }
/** A review card (step 5): what waits for your yes, beside the chat card or goal frame it belongs to (`of`), at `x, y, w, h`
 * on the board. Nothing of it is stored; it goes when it is answered. Drawn (`on`) only near the view and big enough on screen
 * to read; its body then holds the chat's own buttons (put in by the board through a portal). */
interface Rev extends Box { ofAt: string; key: string; kind: ReviewKind; chat: string; goal: string; card: GoalCard | null; of: BoardItem & Box; n: number; el: HTMLDivElement; title: HTMLSpanElement; word: HTMLSpanElement; body: HTMLDivElement; L: Layer | null; on: boolean; /** has been on screen: its body stays, with what was typed in it, while it is out of sight */ made?: boolean }
/** A review card big enough to answer on: the board puts the chat's own approval, question, review queue or goal card into `body`. */
export interface ReviewCard { key: string; kind: ReviewKind; chat: string; goal: string; card: GoalCard | null; body: HTMLDivElement }
/** A widget over the board (step 7): its kind and filter are the item's; what it lists is drawn from the app, by `drawn`.
 * `more`: its words, zone and project boxes are out; `asked`: when what it asks you last changed. */
interface WidgetEl extends WidgetFace { key: string; it: BoardWidget; z: number; bar: HTMLDivElement | null; more: boolean; L: Layer | null; lv: -1 | 0 | 1 | 2; sw: number; sh: number; drawn: string; asked: number }
interface Live { key: string; chat: string; tab?: string; el: HTMLDivElement; title: HTMLSpanElement; word: HTMLSpanElement; body: HTMLDivElement; lw: number; lh: number; shown: boolean; state: string; mounted: boolean; snap?: boolean }
/** A window over the board (step 7): still, its name and a picture of what it last showed; real, a Live over it. */
interface WinEl { key: string; it: BoardWindow; z: number; el: HTMLDivElement; title: HTMLSpanElement; sub: HTMLSpanElement; pic: HTMLDivElement; L: Layer | null; lv: -1 | 0 | 1; sw: number; sh: number; covered: boolean; drawn: string; shot: number }

/** Each window's picture, a still copy of what it last showed, for every board that shows it (this session): by tab and chat. */
const pictures = new Map<string, { el: HTMLElement; w: number; h: number; at: number; parts: number }>();
const picKey = (w: { tab: string; chat?: string }) => `${w.tab}\n${w.chat ?? ""}`;
let picAt = 0;
/** The boards open now: the pictures of their windows stay. */
const openGrids = new Set<ChatCards>();
/** A board closed, or a chat was locked or deleted: lets go of the pictures nobody can go back to, and of the oldest. */
function trimWinPictures() {
  const shown = new Set([...openGrids].flatMap((g) => g.windowKeys()));
  const gone = (key: string) => { const [tab, chat] = key.split("\n"), of = windowChat({ tab: tab!, chat }); return !!of && !canRead(of); };
  for (const key of winPicturesToDrop(pictures, shown, gone)) pictures.delete(key);
}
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
  return { el: copy, w: Math.max(1, Math.round(w)), h: Math.max(1, Math.round(h)), at: ++picAt, parts: to.length };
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

/** A goal's step, in a word. */
const stepState = (s: ItemStatus): { word: string; state: CardState } => (s === "working" ? { word: "Working", state: "working" } : s === "failed" ? { word: "Couldn't finish", state: "failed" } : s === "pending" || s === "skipped" ? { word: s === "skipped" ? "Skipped" : "Waiting", state: "idle" } : { word: "Done", state: "finished" });

const SETTLE_MS = 140;
/** How far from its size a notebook may be drawn while the view zooms, in doublings. */
const NOTE_OFF = 1.5;
const TILE_W = 170; // under this width on screen a card is only its summary, whatever it is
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
const forget = () => { tails.keep(canRead); newest.keep(canRead); trimWinPictures(); };
useApp.subscribe((s, p) => { if (s.chats !== p.chats) forget(); });
useChatLocks.subscribe(forget);

/** After a read that failed, it is tried again. */
const RETRY_MS = 4000;

/** How many changes each chat has staged for review (review mode), read once for every board and again when its turn ends. */
const staged = new Map<string, { n: number; files?: string[] }>();
/** Which files, or for a change to one file what changes in it too: what a card with room to spare says before you open it. */
const stagedNow = (l: StagedEdit[]) => ({
  n: l.length,
  files: [...l.map((e) => `${e.displayPath.split(/[\\/]/).slice(-2).join("/")}, +${e.diff.added} -${e.diff.removed}`),
    ...(l.length === 1 ? l[0]!.diff.hunks.flatMap((h) => h.lines).filter((d) => d.kind !== "context" && d.text.trim()).slice(0, 12).map((d) => `${d.kind === "add" ? "+" : "-"} ${d.text.trim()}`) : [])],
});
const stagedWatch = new Set<() => void>();
function stagedOf(chat: string): number {
  const e = staged.get(chat);
  if (e) return e.n;
  staged.set(chat, { n: 0 });
  if (!firstAsked.length) queueMicrotask(askStaged);
  firstAsked.push(chat);
  return 0;
}
/** Chats never asked about: a board of hundreds asks once which of them have any, and reads only those. */
let firstAsked: string[] = [];
function askStaged() {
  const chats = firstAsked; firstAsked = [];
  const read = (l: string[]) => { for (const c of l) restage(c); };
  if (chats.length === 1) return read(chats);
  api.chatsWithStagedEdits().then((l) => { const any = new Set(l); read(chats.filter((c) => any.has(c))); }, () => read(chats)); // also a computer on an older version, which doesn't know the question
}
const planOf = (chat: string, row = useApp.getState().chats.find((c) => c.id === chat)) => planWaits(useApp.getState().pendingPlanByChat, row);
/** What waits for a yes in chat `chat` but a question: its tool approvals and its changes staged for review. */
const yesOf = (chat: string) => (chat ? (useApp.getState().pendingApprovalByChat[chat]?.length ?? 0) + stagedOf(chat) : 0);
const stagedAre = (chat: string, l: StagedEdit[]) => { const was = staged.get(chat)?.n ?? 0; staged.set(chat, stagedNow(l)); if (l.length !== was) stagedWatch.forEach((f) => f()); };
/** Read chat `chat`'s staged changes again (its turn ended, or its review card was answered). One that fails is asked once more, not for ever: a list asks for every chat there is, also while your computer is away. */
export function restage(chat: string, again = true) { api.listStagedEdits(chat).then((l) => stagedAre(chat, l), () => { if (again) window.setTimeout(restage, RETRY_MS, chat, false); }); }
// The chat's own review queue (ReviewQueue.tsx) read or answered them: the same here.
window.addEventListener("mz-staged", (e) => { const { chat, edits } = (e as CustomEvent<{ chat: string; edits: StagedEdit[] }>).detail; if (staged.has(chat)) stagedAre(chat, edits); });
// A turn that ended may have left changes to look over, whether or not a board is open or the chat has a card.
useApp.subscribe((s, p) => { if (s.streamingByChat !== p.streamingByChat && s.appSettings.reviewQueue) for (const chat of staged.keys()) if (p.streamingByChat[chat] && !s.streamingByChat[chat]) restage(chat); });

// ── Goals on boards (step 3): each goal's detail, read once for every board that shows it and again when it changes ──
/** `old`: it changed while no board was open, so it is read when one next shows it, not each time it changes. */
const goals = new Map<string, { g: GoalDetail | null; gone: boolean; failed?: boolean; asked: boolean; old?: boolean; again?: boolean }>();
const goalWatch = new Set<() => void>();
/** Goes up whenever a goal shown on a board changes: the frames' cards are laid out again. */
let goalVer = 0;
let goalOff: Promise<() => void> | null = null;
const goalSoon = new Map<string, number>();
function readGoal(id: string) {
  const e = goals.get(id) ?? { g: null, gone: false, asked: false };
  goals.set(id, e);
  if (e.asked) { e.again = true; return; } // the answer on its way may be from before the change
  e.asked = true;
  e.old = false;
  api.getGoal(id).then((g) => { goals.set(id, { g, gone: false, asked: false }); }, (x) => {
    const gone = isNotFound(x);
    goals.set(id, { g: gone ? null : e.g, gone, failed: !gone && !e.g, asked: false });
    // Couldn't read it: try again by itself, or, with no board open, when one next shows it.
    if (!gone && !goalSoon.has(id)) goalSoon.set(id, window.setTimeout(() => { goalSoon.delete(id); if (goalWatch.size) readGoal(id); else goals.delete(id); }, RETRY_MS));
  })
    .finally(() => {
      if (e.old) goals.get(id)!.old = true; // changed, while out, with nobody looking
      goalVer++; goalWatch.forEach((f) => f());
      if (e.again) readGoal(id);
    });
}
/** The goals that changed while nobody could see the window. */
const goalsBack = whenSeen(() => { if (goalWatch.size) goals.forEach((e, id) => { if (e.old) readGoal(id); }); });
/** Goal `id` as last read (null while it is first read, or if it is gone); reads it if it hasn't been. */
export function goalFor(id: string): { g: GoalDetail | null; gone: boolean; failed?: boolean } {
  goalOff ??= api.onGoalsChanged((e) => {
    if (!e.id) { goals.forEach((g) => { g.old = true; }); goalsBack(); return; } // whichever: some were missed (tellMissed)
    const had = goals.get(e.id);
    if (!had || goalSoon.has(e.id)) return;
    if (!goalWatch.size || appActivity().hidden) { had.old = true; goalsBack(); return; }
    goalSoon.set(e.id, window.setTimeout(() => { goalSoon.delete(e.id); readGoal(e.id); }, 150)); // a burst of changes reads it once
  });
  const e = goals.get(id);
  if (!e || e.old) readGoal(id);
  return e ?? { g: null, gone: false };
}

// ── The week's goal numbers on boards: read once for every widget that shows them, again when a goal changes ──
const weeks = new Map<string, { s: WeekSummary | null; asked: boolean; old?: boolean; again?: boolean }>();
const weekWatch = new Set<() => void>();
let weekOff: Promise<() => void> | null = null, weekSoon = 0;
function readWeek(goal: string) {
  const e = weeks.get(goal) ?? { s: null, asked: false };
  weeks.set(goal, e);
  if (e.asked) { e.again = true; return; }
  e.asked = true;
  e.old = false;
  api.goalsWeek(undefined, goal || undefined).then((s) => { weeks.set(goal, { s, asked: false }); }, () => { weeks.set(goal, { s: e.s, asked: false }); window.setTimeout(() => { if (weekWatch.size) readWeek(goal); else weeks.delete(goal); }, RETRY_MS); }).finally(() => {
    if (e.old) weeks.get(goal)!.old = true;
    weekWatch.forEach((f) => f());
    if (e.again) readWeek(goal);
  });
}
function weekFor(goal: string): WeekSummary | null {
  weekOff ??= api.onGoalsChanged(whenSeen(() => { window.clearTimeout(weekSoon); weekSoon = window.setTimeout(() => { if (weekWatch.size) [...weeks.keys()].forEach(readWeek); else weeks.forEach((e) => { e.old = true; }); }, 300); }));
  if (!weeks.has(goal) || weeks.get(goal)!.old) readWeek(goal);
  return weeks.get(goal)?.s ?? null;
}

/** How many rows of a flow's bar fit in a band `px` high on screen; with none, only the automation's name is shown. */
export const flowRows = (px: number): 0 | 1 | 2 => (COARSE.matches ? (px >= 80 ? 2 : px >= 48 ? 1 : 0) : px >= 74 ? 2 : px >= 36 ? 1 : 0);

// ── Automations on boards (step 8): every automation, read once for all boards, and each shown one's last runs ──
const autos: { list: Trigger[] | null; runs: Map<string, TriggerRun[]> } = { list: null, runs: new Map() };
export const autoWatch = new Set<() => void>();
/** Goes up whenever an automation shown on a board (or one of its runs) changes: the frames are drawn again. */
let autoVer = 0;
let autoOff: Promise<() => void> | null = null, autoSoon = 0, autosOld = false;
export function readAutos(ids: string[]) {
  void Promise.all([api.listTriggers(true).then((l) => { autos.list = l; }), ...ids.map((id) => api.listTriggerRuns({ triggerId: id, limit: 8 }).then((r) => { autos.runs.set(id, r); }))])
    .catch(() => autosAgain(RETRY_MS)).finally(() => { autoVer++; autoWatch.forEach((f) => f()); });
}
const autosAgain = (ms: number) => { window.clearTimeout(autoSoon); autoSoon = window.setTimeout(() => { if (autoWatch.size) readAutos([...autos.runs.keys()]); else autosOld = true; }, ms); };
const watchAutos = () => { autoOff ??= api.onTriggersChanged(whenSeen(() => autosAgain(150))); }; // a burst of changes reads once
/** Automation `id` as last read (null while it is first read, or if it is gone), with its last runs, newest first. */
export function autoFor(id: string): { t: Trigger | null; gone: boolean; runs: TriggerRun[] } {
  watchAutos();
  if (autosOld) { autosOld = false; readAutos([...autos.runs.keys()]); }
  if (!autos.runs.has(id)) { autos.runs.set(id, []); readAutos([id]); }
  const t = autos.list?.find((x) => x.id === id) ?? null;
  return { t, gone: !!autos.list && !t, runs: autos.runs.get(id) ?? [] };
}
/** Automation `t` from far out: whether it is on, how its last run went, and each step with its own. */
function autoFar(t: Trigger): FarWords {
  const f = fromTrigger(t), run = autoFor(t.id).runs[0], did = run ? didOf(run) : {}, live = run && (run.status === "running" || run.status === "waiting"), status = run && isResting(run) ? "waiting" : run?.status;
  const STEP: Record<string, CardState> = { working: "working", done: "finished", failed: "failed", waiting: "needs" };
  const tone: CardState = !run ? "idle" : ({ running: "working", waiting: "needs", failed: "failed", done: "finished" } as Record<string, CardState>)[status!] ?? "idle";
  return { icon: AUTO_ICON, title: t.name || "Untitled automation", tone: t.enabled || live ? tone : "idle", word: `${t.enabled ? "On" : "Off"}, ${run ? (RUN_WORD[status!] ?? status!).toLowerCase() : "not run yet"}`,
    rows: f.steps.map((s) => { const d = did[s.id]; return { title: nameOf(f, s, Infinity), state: d?.waits ? "needs" : STEP[d?.state ?? ""] ?? "idle", word: d?.word ?? "Not run yet" }; }) };
}
const NOTE_ICON = '<path d="M4 2.5h8.5v11H4z"/><path d="M2.5 5h2M2.5 8h2M2.5 11h2M7 5.5h3M7 8h3"/>';
const AUTO_ICON = '<path d="M9 1.8 3.5 9h4l-.8 5.2L12.5 7h-4z"/>';
/** The automation as a write to it: the same, so a change on the board changes only what it names. */
export const inputOf = (t: Trigger): TriggerInput => ({ id: t.id, name: t.name, kind: t.kind, zoneId: t.zoneId, projectId: t.projectId, prompt: t.prompt, runName: t.runName, config: t.config, steps: t.steps, enabled: t.enabled,
  maxPerHour: t.maxPerHour, retries: t.retries, backoffSeconds: t.backoffSeconds, dailyCapUsd: t.dailyCapUsd, carryOn: t.carryOn, catchUp: t.catchUp });
export const RUN_WORD: Record<string, string> = { running: "Running", waiting: "Waiting for you", done: "Done", failed: "Failed", rejected: "Turned down", skipped: "Skipped", stopped: "Stopped" };

// ── Today's spend (step 7), read once for every board that shows it and again a moment after a chat stops writing ──
type Spend = ReturnType<typeof spendToday> & { days: number[]; at: number };
let spend: { day: string; v: Spend | null; asked: boolean; stale: boolean } | null = null;
const spendWatch = new Set<() => void>();
function spendNow(): Spend | null {
  const day = localDay();
  if (spend && spend.day === day && (!spend.stale || spend.asked)) return spend.v;
  const was = spend?.v ?? null;
  spend = { day, v: was, asked: true, stale: false };
  api.usageHistory(7).then((h) => { spend = { day, v: { ...spendToday(h.daily, h.today ?? day), days: spendDays(h.daily, new Date(noonOf(h.today))), at: noonOf(h.today) }, asked: false, stale: false }; spendWatch.forEach((f) => f()); }, () => { if (spend) spend.asked = false; spendStale(RETRY_MS); });
  return was;
}
let spendSoon = 0;
/** A chat stopped writing: what it spent is in the history a moment later. */
function spendStale(ms = 1500) { window.clearTimeout(spendSoon); spendSoon = window.setTimeout(() => { if (spend) { spend.stale = true; spendWatch.forEach((f) => f()); } }, ms); }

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

/** The wheel over a notebook's list: a spin that began there stays there past the list's end, or a fling to it would throw the board away. */
let spun = -Infinity;
function spins(ev: WheelEvent, stop: HTMLElement): boolean {
  const own = scrolls(ev.target, stop, ev.deltaY) || (ev.timeStamp - spun < 200 && scrolls(ev.target, stop, -ev.deltaY)); // still the same spin, over a list
  if (own) spun = ev.timeStamp;
  return own;
}

let ruler: CanvasRenderingContext2D | null = null;
/** How wide `text` is in `font` (its weight and size) and `el`'s family. */
function widthOf(text: string, font: string, el: Element): number {
  ruler ??= document.createElement("canvas").getContext("2d")!;
  ruler.font = `${font} ${getComputedStyle(el).fontFamily}`;
  return ruler.measureText(text).width;
}

/** Which of the week's counts stay when a widget is small. */
const WEEK_FIRST = ["needs", "done", "failed", "working"];

/** A short line saying what an approval would do: the chat card's own words, then the app's reason for asking, else the call, a part for each of its lines. */
function approvalLine(name: string, args: string): string {
  const s = useApp.getState(), a = askedOf(name, args, s.zones), does = !a.said && a.does && !a.does.whole ? a.does : null;
  const title = wantsTo(name, args, s.mcpServers);
  const what = (does ? [title, does.line].filter(Boolean).join(". ") : a.said || a.call).trim().replace(/\s*\n\s*/g, " · ").replace(/\s+/g, " ");
  const said = what.length > 140 ? cut(what, 139) + "…" : what;
  return does ? `Wants to ${said}` : `Wants to ${title}${said ? ` · ${said}` : ""}`;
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
  private noteEls = new Map<string, NoteEl>();
  private noteHeld = false; private noteTold: NoteEl[] = []; private noteRaf = 0;
  private onNote = (id: string) => { for (const n of this.noteEls.values()) if (n.it.notebook === id && !n.hidden) this.noteFar(n); };
  private expanded = new WeakMap<BoardItem[], { v: number; out: BoardItem[] }>();
  private subs = new WeakMap<BoardGoal, { v: number; cards: BoardChat[] }>();
  private onGoal = () => { this.opts.redraw?.(); if (this.widgets.size) { this.wDirty = true; this.kick(); } if (this.wins.size) this.winsChanged(); };
  private widgets = new Map<string, WidgetEl>(); private widgetN = 0;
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
    /** A goal's "waiting for you" was pressed: bring box `b` (board units, its review card) up to reading size. */
    look?: (b: Box) => void;
    /** A widget's filter was changed on it: the board saves `filter` into item `it`. */
    widget?: (it: BoardWidget, filter: WidgetFilter) => void;
    /** The automation frames that have been near the view: the board puts a flow editor into each body. */
    flows?: (hosts: FlowHost[]) => void;
    /** The notebooks that have been near the view: the board puts each one's card into its body. */
    notes?: (hosts: NoteHost[]) => void;
    /** A window's "open beside the board": its tab in a pane (a workspace section about chat `chat`). */
    openTab?: (tab: string, chat: string) => void;
  }) {
    openGrids.add(this);
    goalWatch.add(this.onGoal);
    this.unsub.push(() => goalWatch.delete(this.onGoal));
    const farWins = () => { for (const w of this.wins.values()) if (w.lv === 0) this.drawWin(w); }; // a window on every goal or automation counts them from far out
    autoWatch.add(farWins); this.unsub.push(() => autoWatch.delete(farWins));
    const onWeek = () => { farWins(); if (this.widgets.size) { this.wDirty = true; this.kick(); } };
    weekWatch.add(onWeek);
    this.unsub.push(() => weekWatch.delete(onWeek));
    autoWatch.add(this.onAuto);
    this.unsub.push(() => autoWatch.delete(this.onAuto));
    noteWatch.add(this.onNote);
    this.unsub.push(() => noteWatch.delete(this.onNote));
    const onSpend = () => { if (this.widgets.size) { this.wDirty = true; this.kick(); } };
    spendWatch.add(onSpend);
    this.unsub.push(() => spendWatch.delete(onSpend));
    const press = (ev: Event) => { this.down = ev.type === "pointerdown"; if (!this.down && this.revWait) release(); };
    const release = () => { if (!this.revWait) return; this.revWait = false; this.revSig = null; this.changed(); };
    window.addEventListener("pointerdown", press, true); window.addEventListener("pointerup", press, true); window.addEventListener("pointercancel", press, true); window.addEventListener("focusout", release, true);
    this.unsub.push(() => { for (const t of ["pointerdown", "pointerup", "pointercancel"]) window.removeEventListener(t, press, true); window.removeEventListener("focusout", release, true); });
    const onStaged = () => { this.revSig = null; this.changed(); };
    stagedWatch.add(onStaged);
    this.unsub.push(() => stagedWatch.delete(onStaged));
    this.unsub.push(onNewDay(() => { // "21:40" is yesterday's now, and so is what was spent
      for (const c of this.cards.values()) { c.want = true; this.dirty.add(c); }
      onSpend();
      if (this.widgets.size) weeks.forEach((_, goal) => readWeek(goal));
      if (this.autoEls.size) autosAgain(150);
    }));
    const onRows = (chat: string) => { for (const c of this.cards.values()) if (c.it.chat === chat) { c.want = true; this.dirty.add(c); } this.kick(); };
    readWatch.add(onRows);
    this.unsub.push(() => readWatch.delete(onRows));
    const wear = (t: ThemePrefs) => wearTheme(paletteOf(t), lookOf(t.gridCards));
    wear(useApp.getState().theme);
    this.unsub.push(useApp.subscribe((s, p) => { if (s.theme === p.theme) return; wear(s.theme); if (lookOf(s.theme.gridCards) !== lookOf(p.theme.gridCards)) this.relook(); }));
    this.unsub.push(useApp.subscribe((s, p) => {
      if (s.streamingByChat !== p.streamingByChat || s.pendingApprovalByChat !== p.pendingApprovalByChat || s.questionsByChat !== p.questionsByChat || s.pendingPlanByChat !== p.pendingPlanByChat || s.chats !== p.chats || s.zones !== p.zones) this.changed();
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
      if (s.lead && g.leadChatId) cards.push({ t: "chat", chat: g.leadChatId, ...s.lead, ...pg, sub: { of: f, goal: f.goal, spent: g.leadSpentUsd } });
      for (const t of s.slots) if (t.chat) cards.push({ t: "chat", chat: t.chat, x: t.x, y: t.y, w: t.w, h: t.h, ...pg, sub: { of: f, goal: f.goal, item: t.id, status: t.status, title: t.title, attempts: t.attempts, spent: t.spent, note: t.note } });
    }
    this.subs.set(f, { v: goalVer, cards });
    return cards;
  }

  private has(chat: string) { for (const c of this.cards.values()) if (c.it.chat === chat) return true; return false; }

  /** How much bigger than on a laptop everything here is drawn (T179): the whole layer is laid out as on one, and shown this
   * many times the size. So a view or a point on the screen is divided by it on the way in. A transform, not `zoom`, so what
   * the page says of where things are is the same in every browser. */
  private ui = 1;
  private scale() {
    const k = cardScale();
    if (k === this.ui) return;
    this.ui = k;
    this.host.classList.toggle("mz-own-scale", k > 1);
    this.host.style.cssText = k > 1 ? `width:${100 / k}%;height:${100 / k}%;transform:scale(${k});transform-origin:0 0` : "";
  }
  private own(v: View): View { const k = this.ui; return { x: v.x / k, y: v.y / k, z: v.z / k }; }

  /** Called with every board frame: the page's items and the view. Cheap when nothing of the cards changed. */
  sync(items: BoardItem[], view: View, cw: number, ch: number, where?: (it: BoardItem) => BoardItem) {
    if (this.asleep) return;
    this.scale();
    const v = this.own(view), W = cw / this.ui, H = ch / this.ui;
    if (W !== this.W || H !== this.H) { this.W = W; this.H = H; this.moved = performance.now(); this.kick(); }
    if (!this.L && items !== this.items && items.some((it) => it.t === "goal" || it.t === "widget" || it.t === "window" || it.t === "auto" || it.t === "notebook")) { this.V = { ...v }; this.L = this.layer(v); } // a frame to lay out before any card
    if (items !== this.items) this.setItems(items);
    if (!this.cards.size && !this.goalEls.size && !this.widgets.size && !this.wins.size && !this.autoEls.size && !this.noteEls.size) return;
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
    if (this.noteEls.size && (where || this.noteHeld)) { this.noteHeld = !!where; this.placeNotes(where); }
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
    for (const n of this.noteEls.values()) seenNote(n, on || n.hidden ? null : n.it.notebook);
    if (on) { cancelAnimationFrame(this.raf); window.clearTimeout(this.timer); this.raf = this.timer = 0; this.hush(); this.stopCamera(); }
    else { for (const c of this.cards.values()) c.want = true; this.V = null; }
  }

  /** Each of this board's windows, as its picture is kept by. */
  windowKeys(): string[] { return [...this.wins.values()].map((w) => picKey(w.it)); }

  destroy() {
    window.clearInterval(this.asking);
    this.unsub.forEach((u) => u());
    this.goalEls.clear();
    this.autoEls.clear();
    for (const n of this.noteEls.values()) seenNote(n, null);
    this.noteEls.clear(); cancelAnimationFrame(this.noteRaf);
    this.widgets.clear();
    this.stopCamera();
    this.wins.clear();
    openGrids.delete(this); trimWinPictures();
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
  reviewItems(z = Infinity): BoardItem[] { return [...this.revs.values()].filter((r) => reviewReads(r, z / this.ui)).map((r) => ({ t: "frame", x: r.x, y: r.y, w: r.w, h: r.h })); }
  /** Card `key` with its review cards beside it (board units), or the first of those: what "N need you" brings into view. */
  reach(key: string): Box | null {
    const c = this.cards.get(key);
    return c ? askReach(c.it, [...this.revs.values()].filter((r) => r.chat === c.it.chat), this.W, this.H) : null;
  }
  private under: { of: BoardItem[]; room: number } | null = null;
  private phone = window.matchMedia(BOARD_PHONE_QUERY);
  /** How tall something `w` by `h` px on screen at zoom `z` is drawn: far out on a phone as tall as its summary needs, as far as the board is empty under it. (Elsewhere things are picked and sized by hand, and their handles are on their own place.) */
  private tall(w: number, h: number, z: number): number {
    const want = farTall(w);
    if (h >= want || !this.items || !this.phone.matches) return h;
    if (this.under?.of !== this.items) this.under = { of: this.items, room: roomUnder(this.items) }; // found once for each change of the board, and only when it is far out
    return Math.min(want, h + this.under.room * z);
  }
  /** How tall `it` is drawn at zoom `z`, in board units: its own height, or further down where `tall` says. */
  private drawnH(it: BoardItem, z: number): number {
    const b = it as Box, far = it.t === "auto" ? isFar(NODE.w, z) : ((it.t === "chat" && !it.sub) || it.t === "widget" || it.t === "window" || it.t === "notebook") && b.w * z < TILE_W;
    return far ? this.tall(b.w * z, b.h * z, z) / z : b.h;
  }
  /** The item drawn at board point (x, y) below its own place there. */
  grownAt(x: number, y: number): BoardItem | undefined {
    const z = this.V?.z ?? 1;
    return this.items?.find((it) => { const b = it as Box, h = b.w && x >= b.x && x <= b.x + b.w && y > b.y + b.h ? this.drawnH(it, z) : 0; return h > b.h && y <= b.y + h; });
  }
  /** Every card and note, a goal's own and the review cards too, as drawn at zoom `z` (board units): what a jump should not leave cut. */
  boxes(z: number): Box[] {
    return [...(this.items ?? []).filter((it) => isPlace(it) || it.t === "note").map((it) => { const b = it as Box; return { x: b.x, y: b.y, w: b.w, h: this.drawnH(it, z / this.ui) }; }), ...(this.reviewItems(z) as Box[])];
  }
  /** The waiting card drawn at screen point (x, y), where it is bigger than its place on the board. */
  waitingAt(px: number, py: number): BoardChat | undefined {
    const V = this.V, x = px / this.ui, y = py / this.ui;
    return V ? [...this.cards.values()].find((c) => c.state === "needs" && c.S && c.lv !== -1 && Math.abs(V.x + (c.it.x + c.it.w / 2) * V.z - x) * 2 < (c.sw * V.z) / c.S.z && Math.abs(V.y + (c.it.y + c.it.h / 2) * V.z - y) * 2 < (c.sh * V.z) / c.S.z)?.it : undefined;
  }

  private setItems(items: BoardItem[]) {
    this.items = items;
    const nth = new Map<string, number>(), keep = new Set<string>(), fresh: string[] = [];
    let moved = 0;
    const keepG = new Set<string>(), keepW = new Set<string>(), keepN = new Set<string>(), keepA = new Set<string>(), keepB = new Set<string>();
    let flows = false, notes = false;
    const had = [...this.widgets.values()], own = new Map(sameWidgets(had.map((w) => w.it), items).map(([i, it]) => [it, had[i]!.key]));
    items.forEach((it, z) => {
      if (it.t === "auto") {
        const n = nth.get("a:" + it.trigger) ?? 0; nth.set("a:" + it.trigger, n + 1);
        const key = `a:${it.trigger}|${n}`;
        keepA.add(key);
        const ae = this.autoEls.get(key) ?? this.makeAuto(key, it, z);
        if (ae.it !== it) { ae.it = it; ae.drawn = ""; ae.host = { ...ae.host, it }; flows ||= ae.on; }
        ae.z = z; ae.el.style.zIndex = String(z);
        this.autoEls.set(key, ae);
        return;
      }
      if (it.t === "notebook") {
        const n = nth.get("b:" + it.notebook) ?? 0; nth.set("b:" + it.notebook, n + 1);
        const key = `b:${it.notebook}|${n}`;
        keepB.add(key);
        const ne = this.noteEls.get(key) ?? this.makeNote(key, it, z);
        if (ne.it !== it) { ne.it = it; ne.host = { ...ne.host, it }; notes ||= ne.on; }
        if (ne.z !== z) { ne.z = z; ne.el.style.zIndex = String(z); }
        this.noteEls.set(key, ne);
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
        if (!this.widgets.size) void readAskedBefore();
        const key = own.get(it) ?? `w|${++this.widgetN}`;
        keepW.add(key);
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
        const ge = this.goalEls.get(key) ?? { key, it, z, el: el("div", "mz-goal"), L: null, drawn: "", far: false };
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
    for (const [k, a] of this.autoEls) if (!keepA.has(k)) { a.el.remove(); this.autoEls.delete(k); flows ||= a.on; }
    if (flows) this.emitFlows();
    for (const [k, n] of this.noteEls) if (!keepB.has(k)) { n.el.remove(); seenNote(n, null); this.noteEls.delete(k); notes ||= n.on; }
    if (notes) this.emitNotes();
    for (const [k, w] of this.widgets) if (!keepW.has(k)) { w.el.remove(); this.widgets.delete(k); }
    for (const [k, w] of this.wins) if (!keepN.has(k)) { w.el.remove(); this.wins.delete(k); if (this.camera?.l.key === k) this.stopCamera(); }
    if (this.goalEls.size) this.placeGoals();
    if (this.autoEls.size) this.placeAutos();
    if (this.noteEls.size) this.placeNotes();
    if (this.widgets.size) this.placeWidgets();
    if (this.wins.size) { this.placeWins(); this.wantRipe = true; }
    if (this.live.some((l) => !keep.has(l.key))) { for (const l of this.live.filter((l) => !keep.has(l.key))) this.dropLive(l); this.emitLive(); }
    if (this.live.length) this.liveMoved = true;
    this.todo = this.todo.filter((c) => this.cards.get(c.key) === c);
    if (fresh.length) void readAskedBefore(fresh);
    if (moved || this.cards.size !== this.listN) this.spread();
    this.revSig = null; // whatever moved may lie where a review card was
    this.listN = -1; // moved, added or taken off: the list is made again
    this.changed();
    this.kick();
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
  /** Closer in: what is laid out already is laid out for the glide's end too, a card a frame and then a kind of thing a frame. */
  private closer = false;
  private kinds: (() => void)[] = [];
  /** The view is on its way to `to`: what will be in sight there and isn't laid out yet is laid out now, for its size there, and
   * scales as a picture until the view gets there. What is laid out already stays the picture it was on the way out; on the way in
   * that would be a far summary blown up, so it follows while the view moves. */
  ahead(view: View) {
    const to = this.own(view);
    if (this.asleep || !this.L || same(this.V, to)) return;
    this.closer = false;
    const closer = to.z > (this.V?.z ?? to.z) * 1.02;
    this.aim = { ...to }; this.moved = performance.now(); // on its way from now, though the view moves with the next frame
    const mid = (c: Card) => Math.hypot(to.x + (c.it.x + c.it.w / 2) * to.z - this.W / 2, to.y + (c.it.y + c.it.h / 2) * to.z - this.H / 2);
    this.todo = [...this.cards.values()].filter((c) => (c.lv === -1 || (closer && c.S?.z !== to.z)) && inSight(c.it, to, this.W, this.H)).sort((a, b) => mid(a) - mid(b));
    for (const c of this.todo) this.early.add(c.el);
    if (this.todo.length) this.place(this.todo.shift()!); // the one it goes to: it may be in sight in the very next frame
    this.placeFrames();
    this.closer = closer;
    this.kinds = closer ? [() => this.placeGoals(), () => this.placeAutos(), () => this.placeNotes(), () => this.placeReviews(), () => this.placeWidgets(), () => this.placeWins()] : [];
    this.kick();
  }
  /** The board opens at `view`: put there by the app, not on the move, so the cards don't wait for it to settle. */
  arrive(view: View) {
    this.scale();
    const to = this.own(view);
    if (!same(this.laid, to)) this.aim = to;
  }
  /** The view the notebooks are laid out for while a big zoom is under way, when it is no longer the layer's. */
  private noteS: View | null = null;
  /** Where `e` of item `it` goes in the layer: its box in the view it is laid out for (the layer's, or for something `hidden`, or that
   * comes closer, that a glide will bring into sight, the glide's end), and what puts it at (x, y) of that view. */
  private spot(e: HTMLElement, it: Box, hidden: boolean, mid: View | null = null) {
    const L = this.L!.S, to = this.aim, early = !!to && (this.early.has(e) || ((hidden || this.closer) && inSight(it, to, this.W, this.H)));
    if (early) this.early.add(e);
    const S = early && to.z !== L.z ? to : mid ?? L, p = through(S, L), b = this.box(it, S);
    return { ...b, S, near: b.near || early, at: (x: number, y: number) => (S === L ? `translate(${Math.round(x)}px,${Math.round(y)}px)` : `translate(${p.x + x * p.k}px,${p.y + y * p.k}px) scale(${p.k})`) };
  }
  /** Everything but the chat cards, in the current layer: frames, review cards, widgets and windows. */
  private placeFrames() { this.placeGoals(); this.placeAutos(); this.placeNotes(); this.placeReviews(); this.placeWidgets(); this.placeWins(); }

  /** Lays card `c` out in the current layer (as `into` when it is a moved copy, in the hand). */
  private place(c: Card, into: Card = c) {
    const L = this.L;
    if (!L) return;
    const t = into;
    if (t.L !== L) { L.el.append(t.el); t.L = L; }
    const b = this.spot(t.el, c.it, t.lv === -1), s = t.el.style;
    t.near = b.near;
    if (!b.near || (t === c && this.summed(c.it))) { s.display = "none"; t.lv = -1; return; }
    let { sx, sy, sw, sh } = b;
    const small = t.state === "needs" && (sw < NEEDS_MIN[0] || sh < NEEDS_MIN[1]);
    if (small) { // however far out, one that needs you stays big enough to see and press
      const [w, h] = waitingSize(c.it, this.needsList().filter((o) => o.key !== c.key), b.S.z);
      sx -= (w - sw) / 2; sy -= (h - sh) / 2; sw = w; sh = h;
    }
    if (sw < TILE_W && !c.it.sub) sh = this.tall(sw, sh, b.S.z);
    s.display = ""; if (small !== (t.el.dataset.up === "1")) t.el.dataset.up = small ? "1" : ""; // drawn bigger than its place: over the card beside it, not under
    t.S = b.S; t.px = Math.round(sx); t.py = Math.round(sy);
    s.transform = b.at(t.px, t.py);
    s.width = `${Math.round(sw)}px`; s.height = `${Math.round(sh)}px`;
    s.borderRadius = `${Math.min(CARD_RADIUS * b.S.z, sw / 4, sh / 4).toFixed(1)}px`; // the box drawn under it has the same corners at every zoom
    const lv = levelOf(sw, sh), bigger = Math.abs(sw - t.sw) > 8 || Math.abs(sh - t.sh) > 8;
    t.sw = sw; t.sh = sh;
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
        window.setTimeout(() => { tails.drop(chat); c.last = ""; c.want = true; this.dirty.add(c); this.kick(); }, 800);
      }
      c.wasWorking = !!st;
      if (st) c.last = st.content;
      const sn = seenOf();
      if (row && (sn[chat] === undefined || (this.entered?.chat === chat && sn[chat]! < row.updatedAt))) { sn[chat] = row.updatedAt; saveSeen(); } // the chat you are in is seen as it goes
      const said = stateOf(chat, { exists: !!row || !s.chats.length, locked: !!row && isLockedNow(s.chats, chat, unlocked), streaming: st, approvals: yesOf(chat), questions: s.questionsByChat[chat]?.length ?? 0, plan: planOf(chat, row), unseen: fresh.has(chat) || (!!row && row.updatedAt > (sn[chat] ?? row.updatedAt)) });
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
        word: c.state === "gone" && this.away ? "On your computer" : stateOf(c.it.chat, { exists: c.state !== "gone", locked: c.state === "locked", streaming: s.streamingByChat[c.it.chat] ?? null, approvals: yesOf(c.it.chat), questions: s.questionsByChat[c.it.chat]?.length ?? 0, plan: planOf(c.it.chat), unseen: c.state === "done" }).word }));
      this.opts.needs?.(rows); this.frameBadges(needing);
    }
    for (const l of this.live) { // at most a few: their heads follow every change
      const c = this.cards.get(l.key);
      if (c) this.headCard(l, c, byId.get(l.chat));
    }
    this.syncReviews();
    if (this.dirty.size && !this.raf && performance.now() - this.moved > SETTLE_MS) this.wake(Math.max(0, this.last + DRAW_GAP_MS - performance.now()));
    else if (this.dirty.size) this.kick();
  }

  // ── Review cards (step 5) ──

  private revs = new Map<string, Rev>();
  /** What was last placed; null: place them again. (Not "", which says that nothing waits.) */
  private revSig: string | null = null;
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
      const title = nameOf(w), word = w.card?.kind === "question" ? reviewWord("question") : reviewWord(w.kind, w.n);
      if (r.title.textContent !== title) r.title.textContent = title;
      drawChip(r.word, "needs", word);
      r.el.setAttribute("aria-label", `${word}: ${title}`);
    });
    for (const [k, r] of this.revs) if (!keep.has(k)) { this.revs.delete(k); r.el.remove(); } // off the list first: taking out the one you typed in ends the typing, which places them again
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
      if (on !== r.on) { r.on = on; flip ||= !r.made; r.made = true; st.display = on ? "" : "none"; }
      if (!on) continue;
      st.transform = b.at(sx, sy);
      st.width = `${Math.round(sw)}px`; st.height = `${Math.round(sh)}px`;
      st.borderRadius = `${Math.min(LOOK_RADIUS[wornLook] * S.z, sw / 4, sh / 4, LOOK_RADIUS[wornLook]).toFixed(1)}px`;
      this.probe.changed = true;
    }
    if (flip) this.emitReviews();
  }

  private emitReviews() { this.opts.reviews?.([...this.revs.values()].filter((r) => r.made).map((r) => ({ key: r.key, kind: r.kind, chat: r.chat, goal: r.goal, card: r.card, body: r.body }))); }

  /** What a card's words would be drawn from now; the same as last time draws nothing. */
  private sigOf(c: Card, row: Chat | undefined, st: StreamingState | null): string {
    const s = useApp.getState(), chat = c.it.chat;
    const sub = c.it.sub, k = sub ? `${sub.status ?? "lead"}/${sub.attempts ?? 0}/${(sub.spent ?? 0).toFixed(2)}/${sub.title ?? ""}` : "";
    const lanes = c.lv === 2 ? Object.values(s.perspectiveStreamsByChat[chat] ?? {}) : [], live = c.lv === 2 ? [st, ...lanes].map((x) => (x ? `${x.content.length}/${x.reasoning.length}/${x.phase}/${x.runningTool ?? ""}/${x.pendingTools.reduce((n, t) => n + 1 + t.args.length, 0)}` : "")).join() + `/${s.messagesByChat[chat]?.length ?? 0}` : "";
    return `${k}|${c.state}|${c.lv}|${row?.title ?? ""}|${row?.updatedAt ?? 0}|${row?.zoneId ?? ""}|${zoneById(s, row?.zoneId)?.accentColor ?? ""}|${c.lv > 0 && st ? st.content.length + "/" + (st.runningTool ?? "") : ""}|${live}|${s.pendingApprovalByChat[chat]?.length ?? 0}/${staged.get(chat)?.n ?? 0}|${s.questionsByChat[chat]?.[0]?.id ?? ""}`;
  }

  /** Puts the card's words in (`now`: all of it in this frame, not in slices): its name and state, and as its width allows, what it is doing and the end of the chat. */
  private draw(c: Card, now = false) {
    if (c.covered) { c.want = true; this.dirty.delete(c); return; } // its real chat lies over it: drawn when that goes
    c.want = false; c.at = this.last = performance.now(); this.dirty.delete(c);
    const s = useApp.getState(), chat = c.it.chat, row = chat ? s.chats.find((x) => x.id === chat) : undefined, st = chat ? s.streamingByChat[chat] ?? null : null;
    c.drawn = this.sigOf(c, row, st);
    if (c.lv < 0) return;
    const said = stateOf(chat, { exists: c.state !== "gone", locked: c.state === "locked", streaming: st, approvals: c.state === "needs" ? yesOf(chat) : 0, questions: c.state === "needs" ? s.questionsByChat[chat]?.length ?? 0 : 0, plan: c.state === "needs" && planOf(chat, row), unseen: c.state === "done" });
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
    // What it asks, whole, before its last words: as many lines as the card has under a name of two (styles.css's heights).
    if (what && lv === 1) c.line.style.setProperty("--lines", String(Math.max(2, Math.floor((c.sh - (sub ? 108 : 90)) / 17)))); else c.line.style.removeProperty("--lines");
    // A goal's card: whose it is, its tries and what it has cost.
    const meta = sub ? [sub.item ? `Try ${Math.max(1, sub.attempts ?? 1)}` : "Lead", costText(sub.spent, false, money)].join(" · ") : "";
    if (sub) c.el.dataset.sub = sub.item ? "item" : "lead";
    drawFace(c, lv, { title, state: c.state, word: away ? "On your computer" : word, zone: c.state === "locked" ? null : zoneById(s, row?.zoneId)?.accentColor, at: c.state === "locked" || c.state === "gone" ? 0 : row?.updatedAt,
      line: lv < 2 ? what || (lv && c.state === "working" ? word : "") : "", meta }, c.sw, c.sh);
    c.el.setAttribute("aria-label", `${title}: ${word}${meta ? `, ${meta}` : ""}`);
    let last: HTMLElement[] = [];
    if (words && !deep) {
      const tail = tails.get(chat, row.updatedAt);
      const msgs = (tail?.messages ?? []).map((m) => ({ role: m.role, text: m.text })), now = st?.content ?? c.last;
      if (now) msgs.push({ role: "assistant", text: now });
      // A step in a goal's frame: a few clean lines of it, not the raw end of its chat (that is there close up).
      const gist = sub ? gistOf(tail?.messages ?? [], now) : "", room = Math.floor((c.sh - 100 - (what ? 40 : 0)) / 16.8);
      if (gist && room > 0) { last = [el("div", "mz-gc-gist", gist)]; last[0]!.style.webkitLineClamp = String(room); }
      if (!sub) last = tailOf(msgs, charsFor(c.sw, c.sh - (sub ? 18 : 0) - (what || c.state === "working" ? 40 : 24))).map((b) => el("div", `mz-gc-${b.k}`, b.s));
    }
    c.body.replaceChildren(...last);
    this.drawAsk(c, lv === 2 ? what : "");
    this.probe.changed = true; this.probe.updates++;
  }

  /** What chat `chat` waits for, in a line; it is answered on its review card beside it, with the chat's own buttons (step 5). */
  private asks(chat: string): string {
    const s = useApp.getState(), a = s.pendingApprovalByChat[chat]?.[0], q = s.questionsByChat[chat]?.[0], ch = staged.get(chat)?.n ?? 0;
    return a ? approvalLine(a.name, a.arguments) : q ? (q.questions.length === 1 ? q.questions[0]!.question : `${q.questions.length} questions`) : ch ? reviewWord("changes", ch) : planOf(chat) ? "A plan is waiting for you" : "";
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
      const b = el("button", "mz-gc-btn yes", "Try again"); b.type = "button";
      b.addEventListener("click", (ev) => { ev.stopPropagation(); b.disabled = true; api.retryGoalItem(sub.goal, sub.item!).catch((e) => { b.disabled = false; reportError("Couldn't try it again")(e); }); });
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

  /** Whether goal, automation or widget `it` shows only its summary from here, or card `it` is one of such a goal's, which stands for it. */
  summed(it: BoardItem): boolean {
    if (it.t === "widget") return [...this.widgets.values()].some((w) => w.it === it && !w.lv);
    if (it.t === "notebook") return [...this.noteEls.values()].some((n) => n.it === it && !n.host.size.now.tier);
    const f = it.t === "chat" ? it.sub?.of : it;
    return !!f && (f.t === "goal" ? [...this.goalEls.values()].some((g) => g.far && g.it === f) : f.t === "auto" && [...this.autoEls.values()].some((a) => a.it === f && !!a.el.dataset.far));
  }
  /** A frame's own size on screen, for its summary. */
  private static box(f: Box, z: number): [number, number] { return [Math.round(f.w * z), Math.round(f.h * z)]; }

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
      const ask = this.askingIn(ge), sig = `${goalVer}|${Math.round(sw)}|${Math.round(sh)}|${ask.length}|${this.named(ge.it, S.z)}`;
      if (sig !== ge.drawn) { ge.drawn = sig; this.drawGoal(ge, S.z, ask); }
      this.probe.changed = true;
    }
  }

  private beside = { sig: "", of: null as BoardItem[] | null, names: new Set<BoardItem>() };
  /** Whether goal `it` has its name beside it at zoom `z`; found once for each change of the board, the zoom or the window. */
  private named(it: BoardGoal, z: number): boolean {
    const b = this.beside, sig = `${z}|${this.W}|${goalVer}`;
    if (b.of !== this.items || b.sig !== sig) this.beside = { sig, of: this.items, names: namesBeside(this.items ?? [], z, this.W, (id) => goalFor(id).g?.title ?? "") };
    return this.beside.names.has(it);
  }
  /** A frame's band, `hh` high on the board now: no higher than a chat card's own header needs, however close the view; its mark, name and level. */
  private bandOf(hh: number, icon: string, name: string): { head: HTMLDivElement; title: HTMLSpanElement; lv: 1 | 2 } {
    const lv = hh < 30 ? 1 : 2, big = wornLook === "glance", touch = COARSE.matches;
    const head = el("div", "mz-goal-head"), flag = el("span", "mz-goal-flag"), title = el("span", "mz-goal-title", name);
    head.style.height = `${lv === 2 ? Math.min(Math.max(hh, touch ? 44 : 30), big ? 60 : 44) : hh}px`;
    head.style.fontSize = `${Math.max(smallest(), Math.min(big ? 19 : 14, hh * 0.36)).toFixed(1)}px`;
    head.dataset.lv = String(lv);
    flag.innerHTML = `<svg viewBox="0 0 16 16" width="1.1em" height="1.1em" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${icon}</svg>`;
    head.append(flag, title);
    return { head, title, lv };
  }

  /** To goal `id`'s first review card. */
  private lookAtGoal(id: string) { const r = [...this.revs.values()].find((x) => x.goal === id); if (r) this.opts.look?.(r); }
  /** The cards of goal frame `ge` that need you. */
  private askingIn(ge: GoalEl): Card[] { return [...this.cards.values()].filter((c) => c.state === "needs" && c.it.sub?.of === ge.it); }
  /** Goal frame `ge` goes over to its summary, or back to its cards: they go at once, or come in their turn. */
  private setFar(ge: GoalEl, far: boolean) {
    if (far === ge.far) return;
    ge.far = far;
    const mine = [...this.cards.values()].filter((c) => c.it.sub?.of === ge.it);
    if (far) for (const c of mine) { c.el.style.display = "none"; c.lv = -1; }
    else { this.todo.push(...mine.filter((c) => !this.todo.includes(c))); this.kick(); }
  }

  private drawGoal(ge: GoalEl, z: number, ask: Card[]) {
    const f = ge.it, { g, gone, failed } = goalFor(f.goal), e = ge.el, look = wornLook, slots = g ? goalLayout(f, g).slots : [];
    this.setFar(ge, isFar(slots[0]?.w ?? 360, z));
    e.replaceChildren(...e.querySelectorAll(":scope > .mz-far"));
    const { head, title, lv } = this.bandOf(GOAL_HEAD * z, WINDOW_ICON.goal!, g?.title ?? (gone ? (this.away ? "A goal" : "Deleted goal") : "Goal"));
    e.setAttribute("aria-label", `Goal: ${title.textContent}`);
    e.dataset.tone = "idle";
    const size = ChatCards.box(f, z), why = gone ? (this.away ? "On your computer" : "This goal was deleted") : failed ? "Couldn't load this goal" : "Reading the goal…";
    if (ge.far && !g) { drawFar(e, { icon: WINDOW_ICON.goal!, title: title.textContent!, tone: gone ? "gone" : "idle", sub: why }, ...size); return; }
    if (!ge.far) drawFar(e, null);
    if (!g) {
      head.append(el("span", "mz-goal-meta", why));
      e.append(head);
      return;
    }
    const n = plannedCount(g.items), inn = g.items.filter((i) => i.status === "merged" || i.status === "done").length, working = g.status === "running" ? g.items.filter((i) => i.status === "working").length : 0, ready = g.cards.filter(cardOpen).length;
    const state = working ? `${working} working` : goalStatus(g), spent = goalSpent(g, money) + limitMisses(g);
    e.dataset.tone = working ? "working" : ready || g.status === "capped" || waitsForYou(g) ? "needs" : "idle";
    if (ge.far) {
      const wants = ask.length ? { text: `${ask.length} need${ask.length > 1 ? "" : "s"} you`, run: () => { const c = this.askingIn(ge)[0]; if (c) this.opts.look?.(c.it); } /* as it is when pressed: the button stays while its words do */ } : ready ? { text: readyWord(g.cards), run: () => this.lookAtGoal(f.goal) } : undefined;
      if (wants) e.dataset.tone = "needs";
      const tone: CardState = goalTone(g, working);
      drawFar(e, { icon: WINDOW_ICON.goal!, title: g.title, tone, word: state, big: n ? String(inn) : undefined, of: `of ${n} ${doneWord(g)}`, steps: { done: inn, working, of: n }, need: wants,
        now: working ? `Now: ${g.items.filter((i) => i.status === "working").map((i) => i.title).join(", ")}` : n ? undefined : noPlan(g), sub: `${spent} spent`,
        rows: g.items.map((i) => ({ title: i.title, ...stepState(i.status) })) }, ...size, this.named(f, z));
      return;
    }
    // What the band says first is the look's: how it is going, how far it is, a row of figures, or the name on the theme's colour.
    const chip = el("span", "mz-gc-chip mz-goal-chip"), tone: CardState = goalTone(g, working);
    chip.dataset.tone = tone; drawChip(chip, tone, state);
    const meta = (t: string) => el("span", "mz-goal-meta", t), far = el("b", "mz-goal-far", n ? `${inn} ` : ""); if (n) far.append(el("small", "", `of ${n}`));
    if (look === "chat") head.append(chip, meta(`${n ? `${inn} of ${n} ${doneWord(g)}` : g.locked ? noPlan(g) : "No plan yet"}, ${spent}`));
    else if (look === "ledger") {
      const facts = el("dl", "mz-goal-facts");
      for (const [k, v] of [...(n ? [[g.kind === "general" ? "Done" : "Merged", `${inn} / ${n}`]] : []), ...(working ? [["Working", String(working)]] : [["", state]]), ["Spent", spent.replace(" of ", " / ")]] as [string, string][]) { const d = el("div", ""); if (k) d.append(el("dt", "", k)); d.append(el("dd", "", v)); facts.append(d); }
      head.append(facts);
    } else head.append(meta(`${n || g.locked ? "" : "No plan yet, "}${state}, ${spent}`), far);
    const open = el("button", "mz-gc-open mz-goal-open"); open.type = "button"; open.title = "Open goal"; open.setAttribute("aria-label", "Open goal"); open.innerHTML = OPEN_ICON;
    open.addEventListener("click", (ev) => { ev.stopPropagation(); openGoals(f.goal); });
    head.append(open);
    if (ready) { // at any size: its review cards are drawn only once there is room to read them
      const see = el("button", "mz-goal-look", readyWord(g.cards, lv !== 2)); see.type = "button";
      see.title = readyWord(g.cards); see.dataset.tone = "needs";
      see.addEventListener("click", (ev) => { ev.stopPropagation(); this.lookAtGoal(f.goal); });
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
    const reach = s.slots.reduce((m, t) => ((finishedStatus(t.status) && t.status !== "skipped") || t.status === "working" ? Math.max(m, t.jx) : m), g.status === "done" && inn ? s.end[0] : s.x0);
    path(`M${s.x0} ${s.trunkY}H${s.end[0]}`, "trunk");
    L.stems.forEach((t, i) => { const c = s.slots[i]!; path(t.kind === "lit" ? `M${c.jx} ${s.trunkY}V${c.above ? c.y + c.h : c.y}` : t.d, t.kind); });
    if (reach > s.x0) path(`M${s.x0} ${s.trunkY}H${reach}`, "done");
    const end = el("div", "mz-goal-end"), k = Math.min(1, Math.max(0.3, z * 1.6));
    end.dataset.on = g.status === "done" && inn ? "1" : "";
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
      const tall = t.h * z;
      box.style.setProperty("--lines", String(Math.max(1, Math.min(3, Math.floor((tall - (tall < 54 ? 3 : 26)) / 18))))); // its name on as many lines as it has
      box.dataset.lv = t.w * z < 90 || t.h * z < 26 ? "0" : t.h * z < 54 ? "1" : "2";
      box.append(el("span", "mz-goal-n", String(t.i + 1)), el("span", "mz-goal-wt", t.title), el("span", "mz-goal-ww", t.status === "pending" && (g.status === "running" || g.status === "paused" || g.status === "planning") ? "Waiting to start" : this.away ? "On your computer" : t.status === "skipped" ? "Skipped" : "Not started"));
      e.append(box);
    }
    const endN = el("div", "mz-goal-endw", nothingDone(g) ? goalStatus(g) : g.status === "done" ? "Done" : n ? `${inn} of ${n}` : "");
    Object.assign(endN.style, { left: `${(s.end[0] - f.x) * z}px`, top: `${(s.trunkY - f.y) * z + Math.max(8, 14 * k)}px`, fontSize: `${Math.max(smallest(), Math.min(15, 15 * z * 1.2)).toFixed(1)}px` });
    if (z * 30 >= 8) e.append(endN);
    if (!n && f.w * z >= 120) { // no plan yet: say so, at a size that reads at any zoom (screen px, like the line's width)
      const none = el("div", "mz-goal-none", noPlan(g));
      Object.assign(none.style, { left: `${f.w * z * 0.62}px`, top: `${(s.trunkY - f.y) * z + 16}px` });
      e.append(none);
    }
  }

  // ── Automation frames (step 8) ──

  private makeAuto(key: string, it: BoardAuto, z: number): AutoEl {
    const e = el("div", "mz-goal mz-auto"), head = el("div", "mz-goal-head"), body = el("div", "mz-auto-body"), told = new Set<() => void>();
    e.append(head, body);
    return { key, it, z, el: e, head, L: null, drawn: "", on: false, told, host: { key, it, body, zoom: { z: 0, sub: (f) => { told.add(f); return () => void told.delete(f); } } } };
  }
  private emitFlows() { this.opts.flows?.([...this.autoEls.values()].filter((a) => a.on).map((a) => a.host)); }

  /** Each automation frame over the board in the current layer: its editor's size, and its name while that is too far out to read. */
  private placeAutos(where?: (it: BoardItem) => BoardItem) {
    const L = this.L;
    if (!L) return;
    let fresh = false;
    for (const ae of this.autoEls.values()) {
      if (ae.L !== L) { L.el.append(ae.el); ae.L = L; }
      const st = ae.el.style, f = (where ? where(ae.it) : ae.it) as BoardAuto, { sx, sy, sw, sh: own, near, S, at } = this.spot(ae.el, f, !ae.drawn || st.display === "none");
      st.display = near ? "" : "none";
      if (!near) continue;
      const sh = isFar(NODE.w, S.z) ? this.tall(sw, own, S.z) : own;
      st.transform = at(sx, sy);
      st.width = `${Math.round(sw)}px`; st.height = `${Math.round(sh)}px`;
      st.borderRadius = `${(Math.min(LOOK_RADIUS[wornLook] * 1.5, f.w / 6, f.h / 6) * S.z).toFixed(1)}px`;
      const { t, gone } = this.away ? { t: null, gone: true } : autoFor(f.trigger);
      if (t && !ae.on) ae.on = fresh = true;
      const zoom = ae.host.zoom;
      if (zoom.z !== S.z) { zoom.z = S.z; st.setProperty("--z", String(S.z)); ae.told.forEach((g) => g()); }
      const sig = `${t ? `${autoVer}${t.name}` : gone}|${S.z}|${f.w}|${Math.round(sh)}`;
      if (sig !== ae.drawn) { ae.drawn = sig; this.autoHead(ae, t, gone, S.z, sh); }
      this.probe.changed = true;
    }
    if (fresh) this.emitFlows();
  }

  private autoHead(ae: AutoEl, t: Trigger | null, gone: boolean, z: number, sh: number) {
    const far = isFar(NODE.w, z), why = gone ? (this.away ? "On your computer" : "This automation was deleted") : "Reading the automation…";
    const hh = FLOW_HEAD * z, title = el("span", "mz-goal-title", t?.name || (t ? "Untitled automation" : gone ? (this.away ? "An automation" : "Deleted automation") : "Automation")), mark = el("span", "mz-goal-flag"), h = ae.head;
    ae.el.setAttribute("aria-label", `Automation: ${title.textContent}`);
    h.style.display = far || (t && flowRows(hh)) ? "none" : ""; // its editor's own bar is there
    h.style.height = `${hh}px`; h.style.fontSize = `${Math.max(smallest(), Math.min(24, hh * 0.32)).toFixed(1)}px`;
    mark.innerHTML = `<svg viewBox="0 0 16 16" width="1em" height="1em" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" aria-hidden="true">${AUTO_ICON}</svg>`;
    h.replaceChildren(mark, title);
    if (!t) h.append(el("span", "mz-goal-meta", why));
    drawFar(ae.el, !far ? null : t ? autoFar(t) : { icon: AUTO_ICON, title: title.textContent!, tone: gone ? "gone" : "idle", sub: why }, Math.round(ae.it.w * z), Math.round(sh));
  }

  /** The step of automation frame `it` whose answer an arrow from board point (x, y) hands on: the one there, or the nearest
   * within reach, and where on the frame the arrow starts. */
  autoNodeAt(it: BoardAuto, x: number, y: number): { key: string; name: string; af: [number, number] } | null {
    const { t } = autoFor(it.trigger);
    if (!t) return null;
    const f = fromTrigger(t, it.np), at = places(f);
    let best: { key: string; name: string; af: [number, number] } | null = null, d = 40;
    for (const s of f.steps) {
      if (s.kind !== "run") continue;
      const [bx, by] = at[s.id]!, dx = Math.max(it.x + bx - x, 0, x - it.x - bx - NODE.w), dy = Math.max(it.y + by - y, 0, y - it.y - by - NODE.h), dd = Math.hypot(dx, dy);
      if (dd <= d) { d = dd; best = { key: s.id, name: nameOf(f, s), af: anchor(it, at[s.id]!) }; }
    }
    return best;
  }
  /** Whether automation `id` is on, as last read. */
  autoOn(id: string): boolean { return !!autoFor(id).t?.enabled; }

  // ── Meeting notebooks ──

  private makeNote(key: string, it: BoardNotebook, z: number): NoteEl {
    const e = el("div", "mz-gc mz-wg mz-nb"), body = el("div", "nb-host"), told = new Set<() => void>();
    e.append(body); e.style.zIndex = String(z); e.setAttribute("role", "group"); e.dataset.tone = "idle";
    body.addEventListener("wheel", (ev) => { if (!ev.ctrlKey && !ev.metaKey && spins(ev, body)) return; ev.preventDefault(); this.opts.wheel?.(ev); }, { passive: false });
    for (const t of ["touchstart", "touchmove", "touchend", "touchcancel"] as const) body.addEventListener(t, this.twoFingers, { passive: false });
    return { key, it, z, el: e, L: null, drawn: "", on: false, told, hidden: true, host: { key, it, body, size: { now: { w: 0, h: 0, tier: 0 }, sub: (f) => { told.add(f); return () => void told.delete(f); } }, has: { current: null } } };
  }
  private emitNotes() { this.opts.notes?.([...this.noteEls.values()].filter((n) => n.on).map((n) => n.host)); }
  /** What the board can ask of card `it` (its menu, a file dropped on it). */
  noteOn(it: BoardItem) { return [...this.noteEls.values()].find((n) => n.it === it)?.host.has.current ?? null; }

  /** Each notebook over the board in the current layer: its box, and how big it is, told to its card one a frame. */
  private placeNotes(where?: (it: BoardItem) => BoardItem) {
    const L = this.L;
    if (!L) return;
    let fresh = false;
    for (const n of this.noteEls.values()) {
      if (n.L !== L) { L.el.append(n.el); n.L = L; }
      const st = n.el.style, { sx, sy, sw, sh: own, near, seen, S, at } = this.spot(n.el, (where ? where(n.it) : n.it) as BoardNotebook, n.hidden, this.noteS);
      seenNote(n, seen ? n.it.notebook : null);
      st.display = near ? "" : "none"; n.hidden = !near;
      if (!near) continue;
      const tier = tierOf(sw, own), sh = tier ? own : this.tall(sw, own, S.z);
      st.transform = at(sx, sy);
      st.width = `${Math.round(sw)}px`; st.height = `${Math.round(sh)}px`;
      st.borderRadius = `${Math.min(LOOK_RADIUS[wornLook] * S.z, sw / 4, sh / 4, LOOK_RADIUS[wornLook] + 2).toFixed(1)}px`;
      if (tier && !n.on) n.on = fresh = true;
      const was = n.host.size.now;
      if (was.tier !== tier || Math.abs(was.w - sw) > (where ? 8 : 0.5) || Math.abs(was.h - sh) > (where ? 8 : 0.5)) {
        n.host.size.now = { w: sw, h: sh, tier };
        if (!this.noteTold.includes(n)) this.noteTold.push(n);
      }
      this.noteFar(n);
      this.probe.changed = true;
    }
    if (fresh) this.emitNotes();
    if (this.noteTold.length) this.tellNotes();
  }
  private tellNotes = () => { cancelAnimationFrame(this.noteRaf); this.noteTold.shift()?.told.forEach((f) => f()); if (this.noteTold.length) this.noteRaf = requestAnimationFrame(this.tellNotes); };

  /** Too far out for its card: its name, how it is and its strip. And what a screen reader hears of it at any size. */
  private noteFar(n: NoteEl) {
    const { nb, full, gone } = noteOf(n.it.notebook), keep = n.it.keep, { w, h, tier } = n.host.size.now, title = nb?.title ?? keep?.title ?? "Notebook";
    const ms = nb ? (full ? lengthOf(nb) : Math.max(nb.audioMs, keep?.ms ?? 0)) : keep?.ms ?? 0, up = writtenUp(nb, keep), rec = !!nb && isRec(nb, pageRecs()), unsaved = !!pageRecs().get(n.it.notebook)?.src;
    const tone: CardState = rec || (nb && busy(nb.status)) ? "working" : unsaved || nb?.status === "failed" ? "failed" : "idle";
    const word = rec ? "Recording" : unsaved ? "Not saved yet" : nb?.error && noTranscriber(nb.error) ? "Not transcribed" : nb ? STATUS[nb.status] : "";
    n.el.setAttribute("aria-label", `Meeting notebook: ${title}${word ? `, ${word.toLowerCase()}` : ms ? `, ${lasts(ms)}` : ""}`);
    n.el.dataset.tone = tone; if (rec) n.el.dataset.rec = ""; else delete n.el.dataset.rec;
    const far: FarWords | null = tier ? null : { icon: NOTE_ICON, title, tone, word: word || undefined, strip: keep?.strip, now: gist(up?.summary, up?.todos.length ?? 0) || (word ? undefined : ms || gone ? undefined : "Nothing recorded yet"), sub: ms ? lasts(ms) : undefined };
    drawFar(n.el, far, Math.round(w), Math.round(h));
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
    const seen = [s.chats, s.pendingApprovalByChat, s.questionsByChat, s.pendingPlanByChat, useChatLocks.getState().unlocked, sig, s.activeChatId];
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
      const st = w.el.style, { sx, sy, sw, sh: own, near, S, at } = this.spot(w.el, (where ? where(w.it) : w.it) as BoardWidget, w.lv === -1);
      if (!near) { if (w.lv !== -1) { st.display = "none"; w.lv = -1; } continue; }
      st.display = "";
      const sh = sw < TILE_W ? this.tall(sw, own, S.z) : own;
      st.transform = at(sx, sy);
      st.width = `${Math.round(sw)}px`; st.height = `${Math.round(sh)}px`;
      st.borderRadius = `${Math.min(LOOK_RADIUS[wornLook] * S.z, sw / 4, sh / 4).toFixed(1)}px`;
      const lv = sw < 170 || sh < 100 ? 0 : sw >= 260 && sh >= 200 ? 2 : 1;
      if (lv !== w.lv || Math.abs(sw - w.sw) > 8 || Math.abs(sh - w.sh) > 8) { w.lv = lv; w.el.dataset.lv = String(lv); w.sw = sw; w.sh = sh; this.drawWidget(w); }
      this.probe.changed = true;
    }
  }

  /** The chats as a widget lists them: every chat you'd find in the sidebar (not sub-agents'), with its state in a word. */
  private widgetChats(): WidgetChat[] {
    const s = useApp.getState(), gone = goneChats(s.chats, s.projects);
    // An archived chat still shows while it writes or waits for you.
    return s.chats.filter((c) => !c.initiatedByZoneId && (!gone.has(c.id) || !!s.streamingByChat[c.id] || !!yesOf(c.id) || !!s.questionsByChat[c.id]?.length || planOf(c.id, c))).map((c) => ({ id: c.id, title: c.title || "Untitled chat", zoneId: c.zoneId, projectId: c.projectId, updatedAt: c.updatedAt, ...this.howIs(c) }));
  }
  private howIs(c: Chat): { state: CardState; word: string } {
    const s = useApp.getState();
    return stateOf(c.id, { exists: true, locked: isLockedNow(s.chats, c.id, useChatLocks.getState().unlocked), streaming: s.streamingByChat[c.id] ?? null, approvals: yesOf(c.id), questions: s.questionsByChat[c.id]?.length ?? 0, plan: planOf(c.id, c), unseen: fresh.has(c.id) || c.updatedAt > (seenOf()[c.id] ?? c.updatedAt) });
  }

  /** What chat `c` asks, to answer on a widget: a tool through the chat's own approval; a question, changes to look over, or a tool whose
   * words are not `whole` on it, where the whole of it is. */
  private askOf(w: WidgetEl, c: WidgetChat, whole: (s: string) => boolean): Ask {
    const s = useApp.getState(), a = s.pendingApprovalByChat[c.id]?.[0], q = s.questionsByChat[c.id]?.[0], ch = staged.get(c.id)?.n ?? 0;
    const open = { text: q && !a ? "Answer it" : "Look at it", run: () => { markSeen(c.id); this.opts.open(c.id); } };
    if (!a) return { what: q ? q.questions[0]?.question ?? "A question for you" : ch ? reviewWord("changes", ch) : c.word, from: c.title, when: "", open, lines: q ? q.questions[0]?.options : staged.get(c.id)?.files };
    const said = approvalLine(a.name, a.arguments).replace("Wants to ", ""), what = said.charAt(0).toUpperCase() + said.slice(1), d = a.diff;
    const answer = (yes: boolean) => () => {
      const now = useApp.getState().pendingApprovalByChat[c.id]?.[0];
      // Only what it says, and not a press meant for the one before it that has just gone.
      if (!now || now.requestedAt !== a.requestedAt) { w.drawn = ""; this.drawWidget(w); return; }
      if (performance.now() - w.asked > 400) useApp.getState().respondApproval(c.id, now.zoneId, yes, undefined, now.requestedAt).catch(reportError("Couldn't answer that"));
    };
    return { what, from: d && (d.added || d.removed) ? `${c.title}, +${d.added} -${d.removed}` : c.title, when: "", open, no: { text: "Deny", run: answer(false) }, ...(onePress(a.name, a.arguments) && whole(what) && !what.endsWith("…") ? { yes: { text: "Approve", run: answer(true) }, key: a.zoneId ? `${c.id}::${a.zoneId}` : c.id } : {}) };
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
    let used = 0, most = 2; // how many lines of an ask's words it shows
    const fit = (n: number, size: number, more = 26) => (n * size <= area ? n : Math.max(1, Math.floor((area - more) / size)));
    if (away) empty = "On your computer";
    else if (kind === "chats" || kind === "needs") {
      all = widgetRows(kind === "needs" ? { state: "needs" } : f, this.widgetChats());
      count = String(all.length);
      if (kind === "needs") {
        if (all.length) tone = "needs"; else count = "";
        // Answered here where there is room for the words and the buttons; else only whose they are.
        // The heights are styles.css's: an ask, each more line of its words, and the rule between two.
        const rule = look === "ledger" ? 1 : 25;
        const size = { chat: touch ? 90 : 76, glance: touch ? 105 : 97, ledger: touch ? 111 : 77, colour: touch ? 98 : 84 }[look], line = { chat: 19, glance: 24, ledger: 18, colour: 23 }[look];
        const font = { chat: "600 14px", glance: "650 19px", ledger: "600 13px", colour: "650 17px" }[look];
        const rows = (what: string) => rowsOf(what, w.sw - (look === "ledger" ? 139 : 40), (t) => widthOf(t, font, w.title));
        most = Math.max(2, Math.min(5, 1 + Math.floor((area - size - 26) / line))); // its words whole where there is room, so it can be answered here
        if (all.length && w.lv > 0 && w.sw >= 210) {
          const asks: Ask[] = [];
          for (const c of all) {
            const a = this.askOf(w, c, (t) => rows(t) <= most);
            const own = size + (Math.min(rows(a.what), most) - 1) * line + (asks.length ? rule : 0);
            if (used + own + (asks.length + 1 < all.length && (asks.length || look === "chat" || look === "ledger") ? 26 : 0) > area) break;
            used += own;
            asks.push(a);
          }
          // Room left over says more of each: a question's answers to pick from, the files a change is in.
          let left = area - used - (all.length > asks.length ? 26 : 0);
          for (const a of asks) {
            const of = a.lines ?? [], n = Math.min(of.length, Math.floor((left - 6) / 20));
            a.lines = n < 1 || (n < 2 && of.length > 1) ? undefined : n === of.length ? of : [...of.slice(0, n - 1), `and ${of.length - n + 1} more`];
            if (a.lines) left -= 6 + a.lines.length * 20;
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
        // Never "$0.00" for what has no price, as on goals and automations; "+" where only some of it has one.
        face.big = v.priced ? `${money(v.total)}${v.part ? "+" : ""}` : v.requests ? "—" : "$0.00";
        face.sub = v.priced && was > 0 ? `${money(Math.abs(v.total - was))} ${v.total < was ? "less" : "more"} than yesterday` : `${asked}${v.requests && !v.priced ? ", not priced" : ""}`;
        const now = new Date(v.at);
        face.days = v.days.map((n, i) => ({ v: n, money: money(n), name: new Date(now.getFullYear(), now.getMonth(), now.getDate() - (v.days.length - 1 - i)).toLocaleDateString(undefined, { weekday: "long" }) }));
        lines = [...(v.priced && was > 0 ? [asked] : []), ...v.zones.map((z) => `${z.name}\t${money(z.cost)}`)];
      }
    } else if (kind === "goals-week") {
      const v = weekFor(f.goal ?? "");
      foot = { text: f.goal ? "Open goal" : "Open Goals", run: () => openGoals(f.goal) };
      if (!v) empty = "Reading the week…";
      else {
        if (look === "ledger") count = String(v.finished + v.failed + v.open);
        face.facts = [{ name: "Finished", n: v.finished, s: "done" }, { name: "Still open", n: v.open, s: "working" }, ...(v.failed ? [{ name: "Failed", n: v.failed, s: "failed" }] : []), { name: "Waiting for you", n: v.cardsWaiting, s: "needs" }];
        if (plain) { // little room: what is waiting for you, then what is done, then the rest of what there is
          const best = face.facts.filter((x) => x.n || x.s === "done").sort((a, b) => WEEK_FIRST.indexOf(a.s) - WEEK_FIRST.indexOf(b.s)).slice(0, Math.max(1, Math.floor(area / (look === "ledger" ? 30 : 28))));
          face.facts = face.facts.filter((x) => best.includes(x));
        }
        lines = weekLines(v).slice(1).filter((l) => !l.endsWith("waiting for you"));
      }
    } else if (kind === "goal") {
      const { g, gone, failed } = f.goal ? goalFor(f.goal) : { g: null, gone: true, failed: false };
      names.goal = g?.title ?? (gone ? "A goal" : "");
      if (f.goal && !gone) foot = { text: "Open goal", run: () => openGoals(f.goal!) };
      if (!g) empty = gone ? (f.goal ? "This goal was deleted" : "No goal picked") : failed ? "Couldn't load this goal" : "Reading the goal…";
      else {
        const n = plannedCount(g.items), inn = g.items.filter((i) => i.status === "merged" || i.status === "done").length, busy = g.status === "running" ? g.items.filter((i) => i.status === "working") : [], ready = g.cards.filter(cardOpen).length;
        tone = busy.length ? "working" : ready || waitsForYou(g) ? "needs" : "idle";
        face.chip = busy.length ? { state: "working", word: `${busy.length} working` } : ready ? { state: "needs", word: readyWord(g.cards, true) } : { state: goalTone(g, 0), word: goalStatus(g) };
        const spent = `${goalSpent(g, money)} spent${limitMisses(g)}`, look2 = readyWord(g.cards);
        if (n) {
          face.big = String(inn); face.of = `of ${n} ${doneWord(g)}`; face.steps = { done: inn, working: busy.length, of: n };
          face.sub = busy.length ? `Now: ${busy.map((i) => i.title).join(", ")}` : look2 || goalStatus(g);
          if (look === "ledger") { // the steps themselves, from the last one finished on
            count = `${inn} / ${n}`;
            const room = Math.max(1, Math.floor((area - (plain ? 0 : 60)) / 31)), from = Math.max(0, Math.min(g.items.findIndex((i) => !finishedStatus(i.status)) - 1, g.items.length - room));
            face.items = g.items.slice(from, from + room).map((i, k) => ({ n: from + k + 1, title: i.title, ...stepState(i.status) }));
            if (busy.length) face.sub = look2; else if (!look2) face.sub = goalStatus(g);
          } else if (busy.length && look2) lines.push(look2);
        } else { face.big = g.locked ? "Locked" : "No plan yet"; face.sub = g.locked ? noPlan(g) : look2 || goalStatus(g); }
        if (!plain) lines.push(spent);
      }
    } else empty = "This widget needs a newer app";
    if (look === "ledger") face.days = face.days?.slice(-Math.max(1, Math.floor((area - 66) / 28))); // whole rows only
    if (face.days) lines = lines.slice(0, Math.max(0, Math.floor((area - (look === "ledger" ? 66 + face.days.length * 28 : look === "glance" ? 180 : 150)) / (look === "ledger" ? 28 : 22)))); // the days before the smaller lines
    const title = widgetTitle(w.it, names);
    const shown = w.lv === 0 || face.asks ? [] : all.slice(0, fit(all.length, row)), more = w.lv > 0 ? all.length - (face.asks?.length ?? shown.length) : 0;
    const rows = shown.map((c) => ({ title: c.title, word: c.word, state: c.state, when: c.state === "locked" ? "" : whenWord(c.updatedAt), open: () => { markSeen(c.id); this.opts.open(c.id); } }));
    const words: WidgetWords = { kind, title, count, tone, rows, more, lines, empty, open: away ? undefined : foot, ...face };
    const sig = JSON.stringify([look, w.lv, most, Math.round(w.sw / 8), Math.round(w.sh / 8), words, shown.map((c) => c.id), f, picks]);
    if (sig === w.drawn) return;
    w.drawn = sig;
    const asks = JSON.stringify(words.asks ?? 0);
    if (asks !== w.el.dataset.asks) { w.el.dataset.asks = asks; w.asked = performance.now(); }
    w.el.style.setProperty("--row", `${row}px`); w.el.style.setProperty("--what", String(most));
    w.el.dataset.wrap = rows.length * (row + 20) + (more ? 26 : 0) <= area ? "1" : ""; // room for every name on two lines
    if (tabs) this.filterBar(w, picks); else if (w.bar) { w.bar.remove(); w.bar = null; w.head.querySelector(".mz-gc-funnel")?.remove(); }
    // A redraw keeps the keys where they were: on the same row or button, or the one now in its place.
    const at = [...w.list.querySelectorAll("button")].indexOf(document.activeElement as HTMLButtonElement);
    drawWidgetFace(w, w.lv, words, look);
    if (words.asks?.some((a) => a.key)) { this.askTick(); this.asking ||= window.setInterval(this.askTick, 1000); }
    const done = face.facts?.[0], left = face.facts?.slice(1).filter((x) => x.n).map((x) => `${x.n} ${x.name.toLowerCase()}`).join(", "); // the week's goals
    drawFar(w.el, w.lv ? null : { icon: WIDGET_ICON[kind] ?? WIDGET_ICON.chats!, title: kind === "spend" && w.sw < 130 ? "Spend" : title, tone, first: true, big: (face.big ?? (done ? String(done.n) : count)) || undefined, of: face.of ?? (done && "finished"), steps: face.steps, now: (all.length ? all[0]!.title : empty) || (done ? left : kind === "spend" ? face.sub?.replace(/ today.*/, "") : face.sub) || undefined }, w.sw, w.sh);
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
      more.addEventListener("click", (ev) => { ev.stopPropagation(); window.clearTimeout(t); const { q: a, zone, project } = w.it.filter ?? {}; w.more = !(w.bar!.dataset.picks === "1"); if (!w.more && (a || zone || project)) set({ q: undefined, zone: undefined, project: undefined }); w.drawn = ""; this.drawWidget(w); if (w.more) q.focus({ preventScroll: true }); });
      w.head.append(more);
    }
    const bar = w.bar, more = w.head.querySelector<HTMLButtonElement>(".mz-gc-funnel")!;
    bar.dataset.picks = picks ? "1" : ""; bar.dataset.on = picks || f.state ? "1" : "";
    more.setAttribute("aria-expanded", String(picks)); more.title = picks ? "Show all, and put the search away" : "Search, zone and project"; more.setAttribute("aria-label", more.title);
    for (const b of bar.querySelectorAll<HTMLButtonElement>(".mz-wg-chip")) b.setAttribute("aria-pressed", String((f.state ?? "") === b.dataset.v));
    const q = bar.querySelector<HTMLInputElement>(".mz-wg-q")!;
    if (document.activeElement !== q && q.value !== (f.q ?? "")) q.value = f.q ?? "";
    for (const p of bar.querySelectorAll<HTMLSelectElement>(".mz-wg-pick")) {
      const k = p.dataset.k as "zone" | "project", list: { id: string; name: string }[] = k === "zone" ? s.zones : liveProjects(s.projects, f.project), any = k === "zone" ? "Any zone" : "Any project";
      const sig = list.map((o) => `${o.id}:${o.name}`).join("|");
      if (p.dataset.sig !== sig) { p.dataset.sig = sig; p.replaceChildren(new Option(any, ""), ...list.map((o) => new Option(o.name || "Untitled", o.id))); }
      const v = f[k] && list.some((o) => o.id === f[k]) ? f[k]! : "";
      if (p.value !== v) p.value = v;
    }
  }

  // ── Windows (step 7) ──

  /** A window's chat, its name or a lock changed: each window's head and picture are drawn again (the same draws nothing). */
  private winsChanged() {
    const s = useApp.getState(), seen = [s.chats, useChatLocks.getState().unlocked, goalVer, s.pendingApprovalByChat, s.questionsByChat, s.pendingPlanByChat, Object.keys(s.streamingByChat).filter((k) => s.streamingByChat[k]).join()];
    if (seen.every((v, i) => v === this.winSeen[i])) return;
    this.winSeen = seen;
    for (const w of this.wins.values()) if (w.lv >= 0) this.drawWin(w);
    for (const l of this.live) if (l.tab) { const w = this.wins.get(l.key); if (w) this.headLive(l, w.title.textContent || "Window", w.sub.textContent || "", "idle"); }
  }

  private makeWin(key: string, it: BoardWindow, z: number): WinEl {
    const e = el("div", "mz-gc mz-wn"), head = el("div", "mz-gc-head"), icon = el("span", "mz-wg-icon"), title = el("span", "mz-gc-title"), sub = el("span", "mz-wn-sub"), pic = el("div", "mz-wn-pic");
    icon.setAttribute("aria-hidden", "true");
    const open = el("button", "mz-gc-open"); open.type = "button"; open.title = phoneNow() ? "Open the chat" : "Open beside the board"; open.setAttribute("aria-label", open.title);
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
      const st = w.el.style, { sx, sy, sw, sh: own, near, S, at } = this.spot(w.el, (where ? where(w.it) : w.it) as BoardWindow, w.lv === -1);
      if (!near) { if (w.lv !== -1) { st.display = "none"; w.lv = -1; } continue; }
      st.display = "";
      const sh = sw < TILE_W ? this.tall(sw, own, S.z) : own;
      st.transform = at(sx, sy);
      st.width = `${Math.round(sw)}px`; st.height = `${Math.round(sh)}px`;
      st.borderRadius = `${Math.min(LOOK_RADIUS[wornLook] * S.z, sw / 4, sh / 4).toFixed(1)}px`;
      const lv = sw < 200 || sh < 130 || (!pictures.has(picKey(w.it)) && !this.winBlock(w.it) && (sw < READ_MIN[0] || sh < READ_MIN[1])) ? 0 : 1; // its picture while that says something, else what it is
      if (lv !== w.lv || Math.abs(sw - w.sw) > 4 || Math.abs(sh - w.sh) > 4) {
        w.lv = lv; w.el.dataset.lv = String(lv); w.sw = sw; w.sh = sh;
        if ((sw < 260) !== ("small" in w.el.dataset)) { if (sw < 260) w.el.dataset.small = ""; else delete w.el.dataset.small; } // small: a thin head, the picture takes the room
        this.drawWin(w);
      }
      this.probe.changed = true;
    }
  }

  /** What a window on every goal or every automation holds, for its summary: how many, and what waits for you. */
  private inside(kind?: string): Pick<FarWords, "tone" | "word" | "big" | "of"> | null {
    if (kind === "goals") { const v = weekFor(""); return v && { tone: v.cardsWaiting ? "needs" : v.open ? "working" : "idle", word: v.cardsWaiting ? `${v.cardsWaiting} waiting` : undefined, big: String(v.open), of: "open" }; }
    if (kind !== "automations") return null;
    if (!autoOff || autosOld) { watchAutos(); autosOld = false; readAutos([...autos.runs.keys()]); }
    if (!autos.list) return null;
    return { tone: "idle", big: String(autos.list.filter((t) => t.enabled).length), of: `of ${autos.list.length} on` };
  }

  /** Puts in a window's name, and its picture (or what stands for one); the same as last time changes nothing on the page. */
  private drawWin(w: WinEl) {
    const s = useApp.getState(), kind = windowOf(w.it.tab), chat = windowChat(w.it), block = this.winBlock(w.it);
    const goal = kind?.kind === "goal" ? goalFor(w.it.tab.slice(5)).g : null;
    const title = !kind ? "Window" : kind.kind === "goal" ? goal?.title || "Goal" : kind.name;
    const sub = block === "Locked chat" ? "" : chat ? s.chats.find((c) => c.id === chat)?.title || "" : "";
    const icon = windowIcon(w.it.tab);
    const pic = block ? null : pictures.get(picKey(w.it)) ?? null;
    // From far out: what is inside, whose it is, and how that chat or goal is getting on.
    const own = !block && !goal && chat ? s.chats.find((c) => c.id === chat) : undefined, at = own && this.howIs(own), steps = goal?.items ?? [], inn = steps.filter((i) => i.status === "merged" || i.status === "done").length, busy = goal?.status === "running" && steps.some((i) => i.status === "working");
    const all = !w.lv && !block ? this.inside(kind?.kind) : null;
    const far: FarWords | null = w.lv ? null : { icon: WINDOW_ICON[icon]!, title, ...(all ?? { tone: block === "Locked chat" ? "locked" : block ? "gone" : goal ? (busy ? "working" : goal.cards.some(cardOpen) || waitsForYou(goal) ? "needs" : goal.status === "done" && inn ? "finished" : "idle") : at?.state ?? "idle", word: block || (goal ? goalStatus(goal) : at ? chipWord(at.state, at.word) : undefined) }), sub: sub || undefined,
      ...(goal && steps.length ? { big: String(inn), of: `of ${plannedCount(steps)} ${doneWord(goal!)}`, steps: { done: inn, working: busy ? steps.filter((i) => i.status === "working").length : 0, of: plannedCount(steps) } } : {}) };
    const sig = JSON.stringify([w.lv, title, sub, icon, block, pic?.at ?? 0, far, far && [w.sw, w.sh]]);
    if (sig !== w.drawn) {
      w.drawn = sig;
      drawFar(w.el, far, w.sw, w.sh);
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
    if (!w || !l.mounted || !l.tab || !l.body.isConnected || !this.canShow(w.it)) return; // locked or deleted meanwhile: none is kept
    pictures.set(picKey(w.it), snapshot(l.body, l.body.clientWidth, l.body.clientHeight));
  }

  private beats = 0; private beatAt = 0;
  private calm = window.matchMedia("(prefers-reduced-motion: reduce)");
  private asking = 0;
  /** How long each ask on a widget has left, said in place: it is not redrawn, so a press on it is never lost. */
  private askTick = () => {
    const all = [...this.widgets.values()].flatMap((w) => [...w.list.querySelectorAll<HTMLElement>(`[${APPROVAL_ATTR}]`)]);
    if (!all.length) { window.clearInterval(this.asking); this.asking = 0; }
    for (const e of all) { const t = e.querySelector(".mz-wg-from time"), left = leftOf(e.getAttribute(APPROVAL_ATTR)!); if (t && t.textContent !== left) t.textContent = left; }
  };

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
          const dots = (c.lv ? c.chip : c.el.querySelector(".mz-far .mz-gc-chip") ?? c.chip).getElementsByTagName("i");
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
    if (same(this.aim, this.V)) this.moved = -Infinity; // the glide has got there: nothing to wait for
    const still = t - this.moved > SETTLE_MS, every = 1000 / Math.max(1, Math.min(60, useApp.getState().appSettings.gridCardUpdatesPerSecond ?? 4));
    this.beats ||= window.setInterval(this.beat, BEAT_MS);
    if (this.drew) { this.drew = false; this.kick(); return; } // the chat handed to React a frame ago is laid out in this one: nothing else beside it
    if (still && this.liveMoved) this.placeLive(true);
    // `laid` too: back at the very view it left (Esc straight after going into a card), what was laid out for the way there is laid out again.
    if (still && this.aim) { this.aim = this.laid = null; this.closer = false; this.kinds = []; this.early.clear(); }
    if (!still && this.L && this.noteEls.size) {
      // A notebook's words are one size at every zoom, so as a picture they shrink to nothing on the way out of a close view:
      // laid out again each time the zoom has come a long way, and for the glide's end once that is near.
      const by = (z: number) => Math.abs(Math.log2(this.V!.z / z)) <= NOTE_OFF, end = this.aim && by(this.aim.z) ? this.aim : null, at = (this.noteS ?? this.L.S).z;
      if (end ? at !== end.z : !by(at)) { this.noteS = { ...(end ?? this.V) }; this.placeNotes(); }
    }
    if (still && this.L && (this.noteS || !same(this.laid, this.V))) {
      this.noteS = null;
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
    } else if (!still && this.aim && this.kinds.length) this.kinds.shift()!();
    else if (!still && this.aim) { // what was read meanwhile for what is laid out ahead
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
    if (c) { l.el.querySelector<HTMLElement>(".mz-gc-dot")!.style.background = c.dot.style.background; this.headCard(l, c); } // gone into before it was ever drawn: it has no words of its own yet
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
  exit(): boolean { if (!this.entered) return false; this.setIn(null); this.placeLive(true); return true; } // a low card is its own height again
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

  private headCard(l: Live, c: Card, row = useApp.getState().chats.find((x) => x.id === l.chat)) {
    const s = useApp.getState();
    this.headLive(l, row?.title || "Untitled chat", stateOf(l.chat, { exists: c.state !== "gone", locked: c.state === "locked", streaming: s.streamingByChat[l.chat] ?? null, approvals: yesOf(l.chat), questions: s.questionsByChat[l.chat]?.length ?? 0, plan: planOf(l.chat), unseen: c.state === "done" }).word, c.state);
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
      let sx = V.x + it.x * V.z, sy = V.y + it.y * V.z, sw = it.w * V.z, sh = (c && l === this.entered ? usedBox(it) : it).h * V.z;
      const show = sw >= READ_MIN[0] && sh >= READ_MIN[1] && sx < this.W && sy < this.H && sx + sw > 0 && sy + sh > 0;
      if (show !== l.shown) {
        if (!show && win) this.keepPicture(l); // the picture it leaves behind is what it showed just now
        l.shown = show; l.el.dataset.shown = show ? "1" : "0"; this.revSig = null; queueMicrotask(() => this.syncReviews());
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
  const { word } = stateOf(it.chat, { exists: !!row, locked, streaming: st, approvals: s.pendingApprovalByChat[it.chat]?.length ?? 0, questions: s.questionsByChat[it.chat]?.length ?? 0, plan: planOf(it.chat, row), unseen: false });
  if (!row || locked) return { ...it, title: row ? row.title || "Untitled chat" : "Deleted chat", state: word };
  // Close up a card holds the chat's messages, further out only its last words: whichever was read.
  const msgs = tails.peek(it.chat)?.messages?.map((m) => ({ role: m.role, text: m.text })) ?? (newest.peek(it.chat) ?? []).flatMap((m) => (m.role === "user" || m.role === "assistant" ? [{ role: m.role, text: textOf(m) }] : [])).filter((m) => m.text);
  if (st?.content) msgs.push({ role: "assistant", text: st.content });
  const words = tailOf(msgs, charsFor(it.w, it.h)).map((b) => (b.k === "you" ? `You: ${b.s}` : b.k === "li" ? `• ${b.s}` : b.s)).join("\n");
  return { ...it, title: row.title || "Untitled chat", state: word, words };
}
