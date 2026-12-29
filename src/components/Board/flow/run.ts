// A run as the flow shows it: how each step did, what it was given and what came out, by step id (the steps may have changed since).
import type { TriggerRun } from "../../../lib/types.ts";
import { isReply, replyWords } from "../../../lib/errors.ts";
import { ON, PREVIOUS, TOKEN, into, order, stepOf, tokenWords, type Flow, type Step } from "./model.ts";

type State = "working" | "done" | "failed" | "waiting" | "skipped" | "off";
export interface Did {
  state: State; word: string;
  /** Its number in the run: what an answer to it names. */
  n: number;
  out?: string; error?: string; yes?: boolean;
  /** `error` as it came, where it is a provider's reply: what Details shows. */
  raw?: string; cost: { costMicros?: number; unpriced?: boolean }; tries: number; note?: string; chat?: string;
  /** At work, but it waits for you: your answer, or the unlock of a chat. */
  waits?: boolean;
  /** What it asks you. */
  asks?: string;
  /** What it asked you, once answered. */
  asked?: string;
  /** MultiZone closed in the middle of it, and it asks whether to go on (or, when it can, do it again). */
  cut?: { canRepeat: boolean };
}
const WORD: Record<string, [State, string]> = {
  running: ["working", "Working"], retrying: ["working", "Trying again"], waiting: ["waiting", "Asks you"], cut_off: ["waiting", "Cut off"], done: ["done", "Done"], approved: ["done", "Yes"],
  skipped: ["skipped", "Skipped"], off: ["off", "Skipped"], rejected: ["off", "Turned down"], stopped: ["failed", "Stopped"], failed: ["failed", "Failed"],
};
/** Every step run `r` is on waits, for your answer or the unlock of a chat: nothing in it is at work. */
export const isResting = (r: TriggerRun) => r.steps.some((s) => s.waits) && r.steps.every((s) => s.waits || (s.status !== "running" && s.status !== "retrying"));
const failure = (t?: string | null) => (t ? { error: replyWords(t), ...(isReply(t) ? { raw: t } : {}) } : {});
/** How each step did in run `r`, by its id; a step that was not come to has none. */
export function didOf(r: TriggerRun): Record<string, Did> {
  const event = Object.entries(r.event ?? {}).filter(([k, v]) => k !== "trigger" && v !== null && typeof v !== "object").map(([, v]) => String(v)).join("\n");
  const out: Record<string, Did> = { on: { state: "done", word: "Done", n: 0, out: event, cost: {}, tries: 0 } };
  r.steps.forEach((e, i) => {
    const w = WORD[e.status]; if (!w) return;
    const tries = e.attempts?.length ?? 0, yes = e.type === "split" && e.status === "done" && !r.locked ? e.output === "yes" : undefined, ask = r.waiting?.find((x) => x.step === i + 1);
    out[e.id ?? `s${i + 1}`] = {
      state: w[0], word: yes === undefined ? (e.waits ? "Waiting" : e.status === "retrying" ? `Trying again (${tries + 1})` : w[1]) : yes ? "Yes" : "No", n: i + 1, cost: e, tries, yes, waits: e.waits,
      ...(e.output && e.type !== "split" ? { out: e.output } : {}), ...failure(e.error || (w[0] === "failed" ? r.error : undefined)),
      ...((e.chatId ?? e.attempts?.at(-1)?.chatId) ? { chat: (e.chatId ?? e.attempts!.at(-1)!.chatId)! } : {}),
      ...(w[0] === "waiting" ? { asks: ask?.message || e.message || "Shall I go on?" } : e.type === "approval" && e.message ? { asked: e.message } : {}), ...(e.status === "cut_off" ? { cut: { canRepeat: !!e.canRepeat } } : {}),
      ...(e.note ? { note: e.note } : e.status === "off" ? { note: "The run went the other way" } : e.status === "skipped" ? { note: "The check said no, so it was skipped" } : e.status === "rejected" ? { note: "You turned it down" } : {}),
    };
  });
  return out;
}
/** What step `id` was handed: the last answer on each path that came to it (src-tauri triggers/flow.rs `previous`). */
function handed(f: Flow, did: Record<string, Did>, id: string): string {
  const from: string[] = [];
  const walk = (at: string) => {
    for (const l of into(f, at)) {
      const d = did[l.from], s = stepOf(f, l.from);
      if (!d || !s || !["done", "skipped"].includes(d.state) || (l.port && d.yes !== (l.port === "yes"))) continue;
      if (s.kind !== "on" && !(d.state === "done" && s.kind === "run")) walk(l.from); else if (!from.includes(l.from)) from.push(l.from);
    }
  };
  walk(id);
  return from.map((x) => did[x]?.out ?? "").join("\n\n");
}
/** What step `s` was given in run `r`, by name: the answers and fields its prompt takes. What sets it off brings its own. */
export function got(f: Flow, r: TriggerRun, did: Record<string, Did>, s: Step): { words: string; text: string }[] {
  const ev = r.event ?? {}, say = (v: unknown) => (v === undefined || v === null ? "" : typeof v === "string" ? v : JSON.stringify(v));
  if (s.kind === "on") return ON[f.on].gives.map(([k, words]) => ({ words, text: say(ev[k]) })).filter((x) => x.text);
  if (s.kind !== "run") return [];
  const tokens = [...new Set([...(s.prompt ?? "").matchAll(TOKEN)].map((m) => m[0]))];
  return tokens.map((t) => { const k = t.replace(/[{}\s]/g, ""); return { words: tokenWords(f, t, s.id), text: t.replace(/\s/g, "") === PREVIOUS ? handed(f, did, s.id) : k[0] === "@" ? did[k.slice(1)]?.out ?? "" : say(ev[k]) }; }).filter((x) => x.text);
}
/** What set run `r` off, in a line. */
export function eventLine(f: Flow, r: TriggerRun): string {
  const ev = r.event ?? {};
  return String(ev.subject ?? ev.title ?? ev.name ?? ev.body ?? ev.time ?? (ON[f.on].gives.map(([k]) => ev[k]).find(Boolean) ?? "")).replace(/\s+/g, " ").slice(0, 90);
}
/** The steps still working in it: what Stop stops. */
export const working = (f: Flow, did: Record<string, Did>) => order(f).filter((s) => did[s.id]?.state === "working");
