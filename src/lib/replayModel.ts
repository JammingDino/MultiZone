// The replay's shape (0.22): a run read as turns and steps, coloured by what
// each moment was, with the run's own numbers on top — after DeepSeek Harness's
// trajectory view and Kilo Code's task timeline. Pure, so it is tested alone.

/**
 * One line of the replay. The event log and the transcript describe the same run
 * from two sides, so both are reduced to this before being interleaved.
 */
export interface ReplayEntry {
  id: string;
  /** Epoch ms this happened at. */
  at: number;
  /** A log line's own time, where `at` is its place among messages dated ahead of it. */
  loggedAt?: number;
  kind: string;
  /** The one-line summary shown in the list. */
  label: string;
  /** Prose — a question, an answer, a tool's output. Shown as written. */
  body?: string | null;
  /** A structured blob (tool arguments, an event's payload), pretty-printed. */
  detail?: string | null;
  /** Names what `detail` is, when it sits under a body. */
  detailLabel?: string;
  /** Extra facts for the header line, e.g. "1.4s · error". */
  meta?: string | null;
  turnId?: string | null;
  /** How long it took, when known (a tool call). */
  durationMs?: number | null;
  /**
   * A tool call, so the replay can draw the same visual the transcript does
   * (0.13.1). Replay is read precisely when something went wrong, so showing a
   * worse view of the call here than in the chat would be the wrong way round.
   */
  tool?: { name: string; args: unknown; parsed: unknown; isError: boolean };
}

/** What a moment was, for colour and for the filter chips. */
export type Category = "you" | "answer" | "tool" | "file" | "problem" | "plan" | "context" | "run";

export const CATEGORY_LABEL: Record<Category, string> = {
  you: "You",
  answer: "Answers",
  tool: "Tools",
  file: "Files",
  problem: "Problems",
  plan: "Plan",
  context: "Context",
  run: "Run",
};

const PROBLEM = new Set(["tool_error", "error", "tool_failed", "turn_error", "tool_invalid", "denial", "cancelled", "runaway", "checks_failed", "cut_off"]);
const CONTEXT = new Set(["instructions", "zone_switch", "zone_fallback", "nudge", "tool_repair"]);

export function categoryOf(kind: string): Category {
  if (PROBLEM.has(kind)) return "problem";
  if (kind === "user_message") return "you";
  if (kind === "assistant_text" || kind === "thinking") return "answer";
  if (kind === "file_change") return "file";
  if (kind.startsWith("plan")) return "plan";
  if (CONTEXT.has(kind)) return "context";
  if (kind === "tool_call" || kind === "tool_result" || kind === "approval") return "tool";
  return "run";
}

/** An entry with where it sits in the run. */
export interface Placed {
  entry: ReplayEntry;
  /** 1-based turn: each message of yours starts one. 0 is anything before the first. */
  turn: number;
  /** 1-based tool step within the turn, for tool results; null otherwise. */
  step: number | null;
}

/**
 * When a line of the log happened, and its detail as shown. Beside messages dated ahead of this computer's clock it says
 * which one it came after (`afterMessageAt`), and it goes just after that one.
 */
export function logged(e: { createdAt: number; detail: string | null }): Pick<ReplayEntry, "at" | "loggedAt"> & { detail: string | null } {
  const mark = /,?"afterMessageAt":(\d+)\}$/;
  const after = e.detail?.match(mark);
  if (!after) return { at: e.createdAt, loggedAt: e.createdAt, detail: e.detail };
  const detail = e.detail!.replace(mark, "}");
  return { at: Number(after[1]) + 0.5, loggedAt: e.createdAt, detail: detail === "{}" ? null : detail };
}

/** The folded line for turns an edit or resend removed. */
export const REMOVED_KIND = "removed_turns";

/**
 * An edit or resend deletes the turns after it, but the log keeps their events,
 * so they would read as more runs of the turn before. Each `messages_removed`
 * event (detail `{from}`) folds the logged entries from `from` up to it into one
 * muted line at the place they were. Entries outside any range pass through.
 */
export function foldRemoved(entries: ReplayEntry[]): ReplayEntry[] {
  const ranges = entries
    .filter((e) => e.kind === "messages_removed")
    .map((e) => {
      let from: unknown;
      try { from = JSON.parse(e.detail ?? "{}").from; } catch { from = undefined; }
      return { id: e.id, from: typeof from === "number" ? from : null, to: e.loggedAt ?? e.at, folded: [] as ReplayEntry[] };
    })
    .filter((r) => r.from !== null);
  if (ranges.length === 0) return entries;
  const out: ReplayEntry[] = [];
  for (const e of entries) {
    const r = e.kind === "messages_removed" ? undefined : ranges.find((x) => e.at >= x.from! && (e.loggedAt ?? e.at) < x.to);
    if (!r) {
      out.push(e);
      continue;
    }
    if (r.folded.length === 0) out.push({ id: "removed:" + r.id, at: e.at, kind: REMOVED_KIND, label: "", turnId: null });
    r.folded.push(e);
  }
  // The removal's own event stands only when nothing was folded for it.
  return out.filter((e) => e.kind !== "messages_removed" || !ranges.some((x) => x.id === e.id && x.folded.length > 0)).map((e) => {
    const r = e.kind === REMOVED_KIND ? ranges.find((x) => "removed:" + x.id === e.id) : undefined;
    if (!r) return e;
    const turns = r.folded.filter((f) => f.kind === "turn_start").length;
    return {
      ...e,
      label: turns > 0 ? `${turns} answer${turns === 1 ? "" : "s"} removed by an edit` : "Removed by an edit",
      body: r.folded.map((f) => f.label).join("\n"),
    };
  });
}

/** Number turns and steps. A turn is what followed one of your messages. */
export function place(entries: ReplayEntry[]): Placed[] {
  let turn = 0;
  let step = 0;
  return entries.map((entry) => {
    if (entry.kind === "user_message" && !entry.label.startsWith("You attached")) {
      turn++;
      step = 0;
    }
    const isStep = entry.kind === "tool_result" || entry.kind === "tool_failed";
    if (isStep) step++;
    return { entry, turn, step: isStep ? step : null };
  });
}

/** The tool a line is about: the transcript's result says, and the log's line carries it in its detail. */
function toolOf(e: ReplayEntry): string {
  if (e.tool) return e.tool.name;
  try { return JSON.parse(e.detail ?? "{}").tool ?? ""; } catch { return ""; }
}

/**
 * Problems as counted in the numbers. A failed call is in the run twice — the log's `tool_error` (or `tool_invalid`)
 * and the transcript's failed result — so the log's line counts only when its turn has no failed result of that tool
 * left for it. Both still show in the list.
 */
function problems(placed: Placed[]): Placed[] {
  const results = new Map<string, number>();
  const call = (p: Placed) => `${p.turn} ${toolOf(p.entry)}`;
  for (const p of placed) if (p.entry.kind === "tool_failed") results.set(call(p), (results.get(call(p)) ?? 0) + 1);
  return placed.filter(({ entry, ...at }) => {
    if (categoryOf(entry.kind) !== "problem") return false;
    if (entry.kind !== "tool_error" && entry.kind !== "tool_invalid") return true;
    const k = call({ entry, ...at }), left = results.get(k) ?? 0;
    if (left) results.set(k, left - 1);
    return !left;
  });
}

export interface RunStats {
  durationMs: number;
  turns: number;
  calls: number;
  problems: number;
  files: number;
}

export function runStats(placed: Placed[]): RunStats {
  const at = placed.map((p) => p.entry.at).filter(Number.isFinite);
  return {
    durationMs: at.length ? Math.max(...at) - Math.min(...at) : 0,
    turns: placed.reduce((n, p) => Math.max(n, p.turn), 0),
    calls: placed.filter((p) => p.step !== null).length,
    problems: problems(placed).length,
    files: placed.filter((p) => p.entry.kind === "file_change").length,
  };
}

/** Case-insensitive search over everything an entry carries. Empty matches all. */
export function matches(entry: ReplayEntry, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  return [entry.label, entry.body, entry.detail, entry.meta, entry.tool?.name]
    .some((s) => typeof s === "string" && s.toLowerCase().includes(q));
}

/** Per-turn summary for the group headers. */
export interface TurnSummary {
  turn: number;
  startAt: number;
  endAt: number;
  calls: number;
  problems: number;
}

export function turnSummaries(placed: Placed[]): Map<number, TurnSummary> {
  const out = new Map<number, TurnSummary>();
  for (const p of placed) {
    const t = out.get(p.turn) ?? { turn: p.turn, startAt: p.entry.at, endAt: p.entry.at, calls: 0, problems: 0 };
    t.startAt = Math.min(t.startAt, p.entry.at);
    t.endAt = Math.max(t.endAt, p.entry.at);
    if (p.step !== null) t.calls++;
    out.set(p.turn, t);
  }
  for (const p of problems(placed)) out.get(p.turn)!.problems++;
  return out;
}

/** `tool {short args} → short result`, the one line a tool step reads as. */
export function toolLine(name: string, args: unknown, outcome: string, result: string | null | undefined): string {
  const a = args && typeof args === "object" ? compactArgs(args as Record<string, unknown>) : "";
  const said = result ? resultWords(result) : "";
  const r = said ? `: ${flat(said, 50)}` : "";
  return `${name}${a ? ` ${a}` : ""} → ${outcome}${r}`;
}

/** What a result says in words: prose as it is, a structured one only its error (the rest is under Output). */
function resultWords(result: string): string {
  if (!/^\s*[{[]/.test(result)) return result;
  try {
    const error = JSON.parse(result)?.error;
    return typeof error === "string" ? error : "";
  } catch { return ""; }
}

/** Words without their Markdown marks. Pairs only: the ** of `2**3` or of a file pattern is part of what was said. */
export const noMarks = (text: string): string =>
  text.replace(/(`+)([^`]+)\1/g, "$2").replace(/(^|[^\w*])\*\*(?=[^\s*/])([^*]*[^\s*])\*\*(?![\w*])/g, "$1$2");

/** A line of the log as a person reads it: no Markdown marks, and its "turn" said as "answer". */
export const plainLabel = (label: string): string =>
  noMarks(label)
    .replace(/^Turn finished$/, "Answer finished")
    .replace(/^You stopped the turn$/, "You stopped the answer")
    .replace(/ started a turn$/, " started an answer");

function compactArgs(args: Record<string, unknown>): string {
  const parts = Object.entries(args)
    .slice(0, 2)
    .map(([k, v]) => `${k}=${typeof v === "string" ? JSON.stringify(flat(v, 30)) : flat(JSON.stringify(v) ?? "", 30)}`);
  return parts.length ? `(${parts.join(", ")}${Object.keys(args).length > 2 ? ", …" : ""})` : "";
}

function flat(text: string, max: number): string {
  const f = text.replace(/\s+/g, " ").trim();
  return f.length > max ? `${f.slice(0, max - 1)}…` : f;
}
