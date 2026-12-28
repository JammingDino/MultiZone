/** Goals (docs/GOALS.md), code or general: the shapes `GET /api/goals/:id` returns, and the review page's grouping. */

import { friendlyError, providerSaid } from "./errors.ts";

export type GoalStatus = "planning" | "running" | "paused" | "done" | "capped" | "cancelled";

export type GoalItem = {
  id: string; goalId: string; position: number; title: string; detail: string | null;
  status: "pending" | "working" | "merged" | "done" | "failed" | "skipped";
  branch: string | null; workDir: string | null; chatId: string | null; attempts: number; note: string | null;
  createdAt: number; updatedAt: number; finishedAt: number | null;
  /** This item's own model; null uses the worker zone's. */
  model: string | null;
  /** What its worker has cost so far (USD); null when nothing says. */
  spentUsd?: number | null;
  /** The model that ran it, once a worker has begun. */
  modelUsed?: string | null;
  /** Not yet finished items only: a range from similar finished items, or just `basis` when fewer than 3 are like it. */
  estimate?: ItemEstimate;
};

export type ItemEstimate = { basis: number; lowMs?: number; highMs?: number; lowUsd?: number | null; highUsd?: number | null; failShare?: number | null };
/** The unfinished items added up: `estimated` of `of` items had a number. */
export type GoalEstimate = { estimated: number; of: number; lowMs?: number; highMs?: number; lowUsd?: number | null; highUsd?: number | null; partial?: boolean; capLeftUsd?: number | null; overCap?: boolean };
export type PlanEstimate = { items: ItemEstimate[]; total: GoalEstimate };

const num = (n: number) => (n < 10 ? n.toFixed(2) : n.toFixed(0));
/** "10-25 min", "2.0-3.5 h", or "45 min to 2.0 h" across the two. */
function timeSpan(lo: number, hi: number): string {
  const [a, b] = [Math.round(lo / 60_000), Math.round(hi / 60_000)];
  const one = (m: number) => (m >= 90 ? `${(m / 60).toFixed(1)} h` : `${Math.max(1, m)} min`);
  if (one(a) === one(b)) return one(a); // 0 and 1 min both read "1 min"
  if (b < 90) return `${Math.max(1, a)}-${b} min`;
  return a >= 90 ? `${(a / 60).toFixed(1)}-${(b / 60).toFixed(1)} h` : `${one(a)} to ${one(b)}`;
}
const usdSpan = (a: number, b: number) => (num(a) === num(b) ? `$${num(a)}` : `$${num(a)}-${num(b)}`);

/** "About 10-25 min, $0.40-0.70", or "No estimate yet (1 like it so far)"; null when there is no history at all. */
export function estimateText(e: ItemEstimate | GoalEstimate | undefined | null): string | null {
  if (!e) return null;
  if (e.lowMs == null || e.highMs == null) {
    const n = "basis" in e ? e.basis : 0;
    return "basis" in e && n > 0 ? `No estimate yet (${n} like it so far)` : null;
  }
  const time = timeSpan(e.lowMs, e.highMs);
  const cost = e.lowUsd != null && e.highUsd != null ? `, ${usdSpan(e.lowUsd, e.highUsd)}` : "";
  const risk = "failShare" in e && e.failShare ? `. ${Math.round(e.failShare * 100)}% of those failed` : "";
  return `About ${time}${cost}${risk}`;
}

/** "partly estimated" for a goal total that covers only some of its items. */
export const totalNote = (e: GoalEstimate) => (e.partial ? ` (partly estimated: ${e.estimated} of ${e.of} items)` : "");

/** "Likely $9-14; your cap is $10": shown when the estimate passes what is left of the cap. A warning only. */
export function capWarning(e: GoalEstimate | null | undefined, cap: number | null | undefined): string | null {
  if (!e?.overCap || e.lowUsd == null || e.highUsd == null || cap == null) return null;
  return `Likely ${usdSpan(e.lowUsd, e.highUsd)}; your limit is $${num(cap)}. It stops at the limit.`;
}

/** Dollars as the Usage page writes them: "$1.20+" when some of it has no price, "—" when none has. */
export const costText = (usd: number | null | undefined, unpriced: boolean | undefined, money: (n: number) => string): string =>
  usd === null || (unpriced && !usd) ? "—" : `${money(usd ?? 0)}${unpriced ? "+" : ""}`;

/** What a goal has spent, of its limit. */
export const goalSpent = (g: Pick<Goal, "spentUsd" | "unpriced" | "capUsd">, money: (n: number) => string): string =>
  `${costText(g.spentUsd, g.unpriced, money)}${g.capUsd != null ? ` of ${money(g.capUsd)}` : ""}`;

/** After it, where a limit can't count all of it; `NO_PRICE` says why. */
export const limitMisses = (g: Pick<Goal, "unpriced" | "capUsd">): string => (g.unpriced && g.capUsd != null ? " · unpriced" : "");
export const NO_PRICE = "Some of this use has no price (set one in Settings → Usage), so the limit can't count it";
export const COST_UNKNOWN = "Some of it has no price (set one in Settings → Usage)";

/** What an automation spent today, of its limit: as a goal's. */
export const spentToday = (t: { spentTodayUsd: number; dailyCapUsd: number | null; unpriced?: boolean }, money: (n: number) => string): string => {
  const g = { spentUsd: t.spentTodayUsd, capUsd: t.dailyCapUsd, unpriced: t.unpriced };
  return `${goalSpent(g, money)} today${limitMisses(g)}`;
};
/** What a run of it, or a step, cost; empty where that is nothing. */
export const runCost = (r: { costMicros?: number; unpriced?: boolean }): string =>
  r.costMicros || r.unpriced ? costText((r.costMicros ?? 0) / 1e6, r.unpriced, (n) => `$${n.toFixed(2)}`) : "";

type Kept = { kind?: string; folderCopy?: boolean };

/** What Cancel does with the work, for the confirm. */
export const cancelDetail = (g: Kept) =>
  g.folderCopy ? "Workers stop. Their copy of your folder is kept, so you can still review and apply its changes."
  : g.kind === "general" ? "Workers stop. The files they made are kept."
  : "Workers stop. Work they hadn't committed is committed on their branches, and the branches are kept.";

/** What the Delete confirm says goes. `files`: how many changed (a copy, never applied) or sit in scratch folders; null when that can't be read. */
export function deleteDetail(g: Kept, files: number | null): string {
  if (g.kind !== "general") return "Branches and chats stay. The goal's record goes.";
  const many = files === 1 ? "file" : "files";
  const goes = files === 0 ? ""
    : g.folderCopy ? (files === null ? " Changes in its copy that you haven't applied go too." : ` It also deletes ${files} changed ${many} that ${files === 1 ? "was" : "were"} never applied.`)
    : files === null ? " Files in its scratch folders go too." : ` It also deletes ${files} ${many} in its scratch folders.`;
  return `Chats stay. The goal's record goes.${goes}`;
}

export type GoalCard = {
  id: string; goalId: string; itemId: string | null; kind: "item" | "question" | "checkin" | "note";
  title: string; body: string; question: string | null; rating: number | null; ticked: boolean; comment: string | null;
  answeredAt: number | null; fedBackAt: number | null; createdAt: number;
};

export type Goal = {
  id: string; title: string; description: string; folder: string; baseBranch: string; goalBranch: string;
  leadZoneId: string | null; workerZoneId: string | null; workerModel: string | null; leadChatId: string | null;
  testCommand: string | null; capUsd: number | null; deadlineAt: number | null; checkinMinutes: number;
  scheduleId: string | null; maxWorkers: number; sandboxed: boolean; status: GoalStatus; note: string | null;
  lastCheckinAt: number | null; createdAt: number; updatedAt: number; spentUsd: number;
  /** Some of it has no price, so `spentUsd` is the least it cost, and the limit can't count the rest. */
  unpriced?: boolean;
  /** `code` (a git folder) or `general` (research, writing, planning: results on `boardId`). */
  kind: GoalKind; finishLine: string | null; boardId: string | null; finishChecks: number;
  /** Its lead's chat is locked and not open here: how it stands, without its words, plan or cards. */
  locked?: boolean;
  /** Why it stands still while still on (goals.rs `standstill`); an older computer sends none. */
  waiting?: GoalWaiting | null;
};

export type GoalWaiting = { kind: "retry" | "pace" | "disk" | "you"; why: string; since: number | null; until: number | null };

/** What a folder-copy goal's workers changed in the copy, against the folder as it was copied. */
export type GoalChanges = { folder: string; files: string[]; added: number; removed: number; patch: string; /** Names the copy as it was read: apply refuses when it changed since. */ tree?: string };

export type GoalKind = "code" | "general";

/** What a goal still needs before it can start; null when nothing. */
export const startNeeds = (g: { kind: GoalKind; description: string; folder: string; blanksLeft: string[]; capBad: boolean }): string | null =>
  !g.description.trim() ? "Say what the goal is first."
    : g.blanksLeft.length ? `Fill in the ${g.blanksLeft[0]} first.`
    : g.kind === "code" && !g.folder.trim() ? "It needs a git folder first. For anything but code, pick “Research, writing or planning”."
    : g.capBad ? "The spending limit has to be a number above 0, or empty."
    : null;

export type GoalSummary = Goal & { itemsTotal: number; itemsMerged: number; openCards: number; openQuestions?: number };
export type GoalDetail = Goal & { estimate?: GoalEstimate | null; folderCopy?: boolean; tokens: number; items: GoalItem[]; cards: GoalCard[]; leadSpentUsd?: number | null };

export type GoalInput = {
  description: string; folder: string; title?: string; baseBranch?: string; projectId?: string; leadZoneId?: string; workerZoneId?: string;
  workerModel?: string; testCommand?: string; capUsd?: number; deadlineAt?: number; checkinMinutes?: number;
  maxWorkers?: number; sandboxed?: boolean; kind?: GoalKind; finishLine?: string;
  /** Start from a template: its blanks come from `params`; what is given beside it wins. */
  templateId?: string; params?: Record<string, string>;
};

/** A saved New-goal form plus a starting plan. Built-in ones have `builtin` and an id `builtin:...`. */
export type GoalTemplate = {
  id: string; name: string; kind: GoalKind; description: string; finishLine: string | null; testCommand: string | null; capUsd: number | null;
  checkinMinutes: number | null; maxWorkers: number | null; leadZoneId: string | null; workerZoneId: string | null; workerModel: string | null; folder: string | null;
  items: { title: string; detail?: string }[]; builtin: boolean; uses: number; blanks: string[];
  history?: { finished: number; lowUsd: number; highUsd: number; lowMs: number; highMs: number };
};

/** The text with each `{{name}}` replaced by its value; a blank with no value yet stays as it is. */
export const fillBlanks = (text: string, vals: Record<string, string>) => text.replace(/\{\{\s*([^{}]*?)\s*\}\}/g, (m, n: string) => (vals[n]?.trim() ? vals[n].trim() : m));

/** "used 4 times, usually $5-7, 2-3 h": what a template's finished goals cost and took. */
export function templateHistory(t: GoalTemplate): string | null {
  if (!t.uses) return null;
  const h = t.history;
  const range = (a: number, b: number, f: (n: number) => string) => (f(a) === f(b) ? f(a) : `${f(a)}-${f(b)}`);
  const usd = (n: number) => (n < 10 ? n.toFixed(2) : String(Math.round(n)));
  const hours = h && h.highMs >= 3_600_000;
  const time = (ms: number) => String(hours ? Math.round(ms / 360_000) / 10 : Math.max(1, Math.round(ms / 60_000)));
  return `used ${t.uses} time${t.uses === 1 ? "" : "s"}${h ? `, usually $${range(h.lowUsd, h.highUsd, usd)}, ${range(h.lowMs, h.highMs, time)} ${hours ? "h" : "min"}` : ""}`;
}

/** Cards in day groups, newest day first, each labelled Today, Yesterday or the date. */
export function cardsByDay(cards: GoalCard[], now = Date.now()): { label: string; cards: GoalCard[] }[] {
  const day = (t: number) => new Date(t).toDateString();
  const today = day(now);
  const yesterday = day(new Date(now).setDate(new Date(now).getDate() - 1)); // by the calendar: a day may be 23 or 25 hours
  const groups: { label: string; cards: GoalCard[] }[] = [];
  for (const c of [...cards].sort((a, b) => b.createdAt - a.createdAt)) {
    const d = day(c.createdAt);
    const label = d === today ? "Today" : d === yesterday ? "Yesterday" : new Date(c.createdAt).toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" });
    const last = groups[groups.length - 1];
    if (last?.label === label) last.cards.push(c);
    else groups.push({ label, cards: [c] });
  }
  return groups;
}

/** Whether a card still wants the user: a finished item or a question nobody has answered. */
export const cardOpen = (c: GoalCard) => c.answeredAt == null && (c.kind === "item" || c.kind === "question");
/** What waits for the user, in words. The questions come first: the goal may stand still for those, never for work to look over. `short`: for little room. */
export function waitWord(open: number, questions = 0, short = false): string {
  if (!open) return "";
  if (!questions) return `${open} to look over`;
  const q = `${questions} question${questions === 1 ? "" : "s"}`;
  return short ? q : `${q} for you${open > questions ? `, ${open - questions} to look over` : ""}`;
}
export function readyWord(cards: GoalCard[], short = false): string {
  const open = cards.filter(cardOpen);
  return waitWord(open.length, open.filter((c) => c.kind === "question").length, short);
}

/** Why a goal isn't getting on, in one line (its note's first sentence); null while it works, or once it is over. */
export function stuckLine(g: { status: string; note?: string | null }): string | null {
  if (!g.note || g.status === "done" || g.status === "cancelled") return null;
  const t = plainFailure(g.note).replace(/\*\*/g, "");
  return (/^[\s\S]*?[.?!](?= [A-Z])/.exec(t)?.[0] ?? t).replace(/\.$/, "");
}

export const STATUS_LABEL: Record<GoalStatus, string> = {
  planning: "Planning", running: "Running", paused: "Paused", done: "Done", capped: "Stopped at its limit", cancelled: "Cancelled",
};

/** How many items got finished: the list's count, or the detail's items. */
export const finishedItems = (g: { itemsMerged?: number; items?: { status: string }[] }) => g.itemsMerged ?? g.items?.filter((i) => i.status === "merged" || i.status === "done").length ?? 0;
/** What its finished items are called: a code goal's are merged. */
export const doneWord = (g: { kind?: string }) => (g.kind === "general" ? "done" : "merged");
/** Over, with nothing merged or done. The stored status stays "done". */
export const nothingDone = (g: { status: string; itemsMerged?: number; items?: { status: string }[] }) => g.status === "done" && !finishedItems(g);
/** What stands where the plan would, when there is none to show. */
export const noPlan = (g: { locked?: boolean }) => (g.locked ? "Unlock its chat to see it" : "No steps planned yet");
type Standing = { status: string; locked?: boolean; itemsMerged?: number; items?: { status: string }[]; waiting?: { kind: string } | null; openQuestions?: number; cards?: { kind: string; answeredAt: number | null }[] };
/** Waiting, and only the user can get it on: the engine says so, or a question is open beside the wait. */
export const waitsForYou = (g: Standing) => !!g.waiting && (g.waiting.kind === "you" || (g.openQuestions ?? g.cards?.filter((c) => c.kind === "question" && c.answeredAt == null).length ?? 0) > 0);
/** A goal's status as the app says it. */
export const goalStatus = (g: Standing): string => (g.locked ? "Locked" : nothingDone(g) ? "Nothing finished" : g.waiting ? (waitsForYou(g) ? "Waiting for you" : "Waiting") : STATUS_LABEL[g.status as GoalStatus] ?? g.status);
/** The tone a goal's card wears; `working`: how many workers are on it now. */
export const goalTone = (g: Standing, working: number): "working" | "needs" | "finished" | "idle" =>
  working ? "working" : g.waiting ? (waitsForYou(g) ? "needs" : "idle") : g.status === "capped" || g.status === "paused" ? "needs" : g.status === "done" && finishedItems(g) ? "finished" : "idle";

/** An item's model where it isn't the goal's worker default (`workerModel`, else the worker zone's); null says nothing. */
export function ownModel(g: { workerModel: string | null }, it: { model: string | null; modelUsed?: string | null }, zoneModel?: string | null): string | null {
  const m = it.modelUsed || it.model;
  return m && m !== (g.workerModel || zoneModel) ? m : null;
}

/** `GET /api/goals/summary`: one week (Monday to Sunday, local time) of finished work, numbers only. */
export type WeekSummary = {
  week: string; from: number; to: number; prev: string; next: string | null;
  finished: number; failed: number; open: number; goalsDone: number; cardsWaiting: number;
  spentUsd: number; unpriced?: boolean; leadUsd?: number; leadUnpriced?: boolean; activeMs: number; fixRounds: number; hitTryLimit: number;
  priciest: { goalId: string; goal: string; itemId: string; title: string; usd: number } | null;
  estimate: { scored: number; inRange: number; timeOverPct: number | null };
  goals: { goalId: string; title: string; spentUsd: number; activeMs: number; finished: number; failed: number }[];
};

/** The week in short lines, empty ones left out: "7 finished, 1 failed, 3 still open", "$4.20 spent over 2.5 h". */
export function weekLines(s: WeekSummary): string[] {
  const out: string[] = [];
  const counts = [s.finished && `${s.finished} finished`, s.failed && `${s.failed} failed`, s.open && `${s.open} still open`, s.goalsDone && `${s.goalsDone} goal${s.goalsDone === 1 ? "" : "s"} done`].filter(Boolean);
  out.push(counts.join(", ") || "Nothing finished yet");
  const time = s.activeMs >= 5_400_000 ? `${(s.activeMs / 3_600_000).toFixed(1)} h` : `${Math.max(1, Math.round(s.activeMs / 60_000))} min`;
  if (s.unpriced && !s.spentUsd) out.push(`${time} of work, not priced`);
  else if (s.spentUsd > 0 || s.activeMs > 0) out.push(`${costText(s.spentUsd, s.unpriced, (n) => `$${n.toFixed(2)}`)}${s.leadUsd ? ` ($${s.leadUsd.toFixed(2)}${s.leadUnpriced ? "+" : ""} of it the lead)` : ""} spent over ${time} of work`);
  if (s.estimate.scored > 0) {
    const o = s.estimate.timeOverPct;
    out.push(`${s.estimate.inRange} of ${s.estimate.scored} finished within the estimated time range`);
    if (o) out.push(`On average: ${Math.abs(o)}% ${o > 0 ? "over" : "under"} the middle of the range`);
  }
  if (s.fixRounds || s.hitTryLimit) out.push(`Sent back to be fixed ${s.fixRounds === 1 ? "once" : `${s.fixRounds} times`}${s.hitTryLimit ? `, ${s.hitTryLimit} given up after three tries` : ""}`);
  if (s.priciest) out.push(`Cost the most: ${s.priciest.title} ($${s.priciest.usd.toFixed(2)})`);
  if (s.cardsWaiting) out.push(`${s.cardsWaiting} waiting for you`);
  return out;
}

/** A provider's raw reply to a goal's turn, as a sentence in the app's own words. */
export const plainReply = (raw: string): string => {
  const said = providerSaid(raw);
  const { headline } = friendlyError(raw, { headline: said ? `The provider said “${said}”` : "Something went wrong; its chat has the details", hint: "", action: null });
  return `${headline.replace(/\.$/, "")}.`;
};

/** "The worker's turn failed: <the provider's raw reply>", with the reply in the app's own words. */
export const plainFailure = (t: string): string => t.replace(/(turn failed: )([\s\S]*?)(?=\n\n| It tries again|$)/g, (_, start: string, raw: string) => start + plainReply(raw));

/** A goal as the app shows it: every failure in plain words. */
export const plainGoal = (g: GoalDetail): GoalDetail => ({
  ...g, note: g.note && plainFailure(g.note),
  items: g.items.map((i) => ({ ...i, note: i.note && plainFailure(i.note) })),
  cards: g.cards.map((c) => ({ ...c, body: c.body && plainFailure(c.body) })),
});
