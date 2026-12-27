// An automation as a flow: its steps and the lines between them, what may join what, and the way there and back to what is
// stored (Trigger in lib/types.ts, docs/TRIGGERS.md "Two ways"). Pure, apart from how it is drawn, so the test runs it as it is.
import { atTime } from "../../../lib/automationRows.ts";
import type { StepCondition, Trigger, TriggerInput, TriggerKind, TriggerStep } from "../../../lib/types.ts";

/** A yes or no about an answer (`of`: whose, "on" for what set it off; none: the one before). */
export interface Check { type: "contains" | "notContains" | "model"; text: string; of?: string }
export interface Step {
  id: string; name: string;
  /** on: what sets it off. run: a zone does something. split: yes one way, no the other. ask: only asks you. */
  kind: "on" | "run" | "split" | "ask";
  /** None: the automation's own zone, and as many tries as it says. */
  zone?: string | null; prompt?: string; retries?: number;
  /** run and ask: "only if". split: its question. */
  check?: Check | null;
  /** What it asks you before it runs. */
  ask?: string | null;
}
export type Port = "" | "yes" | "no";
export interface Line { id: string; from: string; port: Port; to: string }
export interface Flow {
  name: string; on: TriggerKind; config: Record<string, any>; zone: string | null; retries: number;
  steps: Step[]; lines: Line[];
  /** Where steps were put by hand, from the frame's corner. */
  at: Record<string, [number, number]>;
}

/** What each way of setting off is called, what it gives the steps (docs/TRIGGERS.md), and the one that says most. */
export const ON: Record<TriggerKind, { name: string; says: string; gives: [string, string][]; main: string }> = {
  imap: { name: "An email", says: "From any mail account", gives: [["from", "Sender"], ["subject", "Subject"], ["body", "Email text"]], main: "body" },
  gmail: { name: "A Gmail message", says: "Matching a Gmail search", gives: [["from", "Sender"], ["subject", "Subject"], ["body", "Email text"]], main: "body" },
  schedule: { name: "A time", says: "Daily, weekly or every few minutes", gives: [["time", "Time"]], main: "time" },
  folder: { name: "A file", says: "New in a folder", gives: [["name", "File name"], ["path", "File"]], main: "path" },
  github: { name: "GitHub", says: "An issue, pull request or comment", gives: [["title", "Title"], ["body", "Issue text"], ["author", "Author"], ["number", "Number"]], main: "body" },
  calendar: { name: "A calendar event", says: "Some minutes before it starts", gives: [["title", "Event"], ["start", "Starts"], ["location", "Place"], ["description", "Notes"]], main: "title" },
  webhook: { name: "A web call", says: "Any app or script calls it", gives: [["body", "What was sent"]], main: "body" },
};
const DAYS = ["Sundays", "Mondays", "Tuesdays", "Wednesdays", "Thursdays", "Fridays", "Saturdays"];
export function onWords(f: Pick<Flow, "on" | "config">): string {
  const c = f.config ?? {};
  switch (f.on) {
    case "imap": return `Each email${c.from ? ` from "${c.from}"` : ""}${c.subject ? ` with "${c.subject}"` : ""}${c.username ? ` to ${c.username}` : ""}`;
    case "gmail": return `Each Gmail message${c.query ? `: ${c.query}` : ""}`;
    case "schedule": {
      const days: number[] = Array.isArray(c.weekdays) ? c.weekdays : [];
      return c.repeat === "once" ? `Once, ${c.runAt ? new Date(c.runAt).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" }) : "at a time you pick"}`
        : c.repeat === "interval" ? `Every ${c.intervalMinutes ?? 60} minutes`
        : c.repeat === "weekly" ? `${days.join() === "1,2,3,4,5" ? "Weekdays" : days.map((d) => DAYS[d]).join(", ") || "Weekly"} at ${atTime(c.timeOfDay ?? "09:00")}` : `Every day at ${atTime(c.timeOfDay ?? "09:00")}`;
    }
    case "folder": { const g = (Array.isArray(c.globs) ? c.globs : []).filter((x: string) => x !== "*"); return c.path ? `Each ${String(c.events ?? "created") === "changed" ? "changed" : "new"} ${g.join(", ") || "file"} in ${String(c.path).split(/[\\/]/).filter(Boolean).at(-1) ?? c.path}` : "Each new file in a folder"; }
    case "github": return `${({ issue: "Each new issue", pr: "Each new pull request", label: `Each "${c.label ?? ""}" label`, comment: `Each comment with "${c.word ?? ""}"` } as Record<string, string>)[c.event] ?? "Each new issue"} in ${c.repo || "a repository"}`;
    case "calendar": return !c.icsUrl && c.mode === "new" ? "Each new event" : `${c.minutesBefore ?? 15} minutes before each event`;
    case "webhook": return "Each time its address is called";
  }
}

export const stepOf = (f: Flow, id: string) => f.steps.find((s) => s.id === id);
export const into = (f: Flow, id: string) => f.lines.filter((l) => l.to === id);
export const outOf = (f: Flow, id: string, port?: Port) => f.lines.filter((l) => l.from === id && (port === undefined || l.port === port));
export const portsOf = (s: Step): Port[] => (s.kind === "split" ? ["yes", "no"] : [""]);
/** What a step is called: its name, else what it does in its first `most` words. */
export function nameOf(f: Flow, s: Step | undefined, most = 4): string {
  if (!s) return "A step that was taken out";
  if (s.name.trim()) return s.name;
  if (s.kind === "on") return ON[f.on].name;
  if (s.kind === "split") return "Yes or no?";
  if (s.kind === "ask") return "Ask you";
  const words = (s.prompt ?? "").replace(TOKEN, "").split(/[.\n:?!]/).map((x) => x.trim()).find(Boolean)?.split(/\s+/) ?? [];
  return words.length ? words.slice(0, most).join(" ").replace(/[,;]$/, "") : "New step";
}

/** Everything that comes before step `id`, nearest first. */
export function before(f: Flow, id: string): string[] {
  const out: string[] = [], q = [id];
  while (q.length) for (const l of into(f, q.shift()!)) if (!out.includes(l.from)) { out.push(l.from); q.push(l.from); }
  return out;
}
/** The steps whose answers step `id` is handed: a split or a question passes on what it was given. */
export function givers(f: Flow, id: string): Step[] {
  const out: Step[] = [];
  const walk = (at: string) => { for (const l of into(f, at)) { const s = stepOf(f, l.from)!; if (s.kind === "split" || s.kind === "ask") walk(s.id); else if (!out.includes(s)) out.push(s); } };
  walk(id);
  return out;
}
/** The steps in the order they run, one path after the other; those joined to nothing last. */
export function order(f: Flow): Step[] {
  const out: Step[] = [], done = new Set<string>();
  const visit = (id: string) => {
    if (done.has(id) || into(f, id).some((l) => !done.has(l.from))) return; // a step two paths meet in waits for both
    done.add(id); out.push(stepOf(f, id)!);
    for (const p of portsOf(stepOf(f, id)!)) for (const l of outOf(f, id, p)) visit(l.to);
  };
  visit("on");
  for (const x of f.steps) if (!into(f, x.id).length) visit(x.id);
  return out;
}

// ── Words in a prompt that stand for something: {{previous}}, {{@<step>}} (a step's answer) and {{<field>}} of what set it off ──
export const TOKEN = /\{\{\s*(@?[\w.-]+)\s*\}\}/g;
const inner = (token: string) => token.replace(/^\{\{\s*|\s*\}\}$/g, "");
export const PREVIOUS = "{{previous}}";
/** Words typed beside an answer that stood alone would be glued to it where it is filled in ("second0001"): which sides
 * of `token` in `now` need a line break. None when the prompt held more than that one answer before (`was`), so what
 * someone wrote on purpose stays as written. */
export function apart(was: string, now: string): { token: string; before: boolean; after: boolean } | null {
  const token = /^\s*(\{\{[^{}]*\}\})\s*$/.exec(was)?.[1], at = token ? now.indexOf(token) : -1;
  if (!token || at < 0) return null;
  const head = now.slice(0, at), tail = now.slice(at + token.length);
  return { token, before: /\S/.test(head) && !head.endsWith("\n"), after: /\S/.test(tail) && !tail.startsWith("\n") };
}
/** A token in words, as step `at`'s prompt means it. */
export function tokenWords(f: Flow, token: string, at: string): string {
  const k = inner(token);
  if (k[0] === "@") return `${nameOf(f, stepOf(f, k.slice(1)))}: answer`;
  if (k === "event") return "Everything it got";
  if (k === "time") return "Time";
  if (k === "previous") { const g = givers(f, at); return g.length > 1 ? "The answers before it" : g[0]?.kind === "run" ? `${nameOf(f, g[0])}: answer` : "What set it off"; }
  return ON[f.on].gives.find((g) => g[0] === k)?.[1] ?? k;
}
const field = (f: Flow) => `{{${ON[f.on].main}}}`;
/** What step `id` can be given: the answers and fields before it. */
export function givable(f: Flow, id: string): { token: string; words: string }[] {
  const near = givers(f, id), all = before(f, id).map((b) => stepOf(f, b)!), out: string[] = [];
  if (near.some((s) => s.kind === "run")) out.push(PREVIOUS);
  for (const s of all) if (s.kind === "run" && !(near.length === 1 && near[0] === s)) out.push(`{{@${s.id}}}`);
  if (all.some((s) => s.kind === "on")) out.push(...ON[f.on].gives.map((g) => `{{${g[0]}}}`));
  return out.map((token) => ({ token, words: tokenWords(f, token, id) }));
}

// ── Changing it ──
/** A name no step or line of `f` has. */
export function newId(f: Flow, p = "k"): string {
  let id: string;
  do id = p + Math.random().toString(36).slice(2, 7); while (f.steps.some((s) => s.id === id) || f.lines.some((l) => l.id === id));
  return id;
}
/** The id a new run gets: the automation's own run (s1) while it has none. */
export const runId = (f: Flow) => (stepOf(f, "s1") ? newId(f) : "s1");
export interface Verdict { ok: boolean; how: "next" | "join" | "both" | "read" | "no"; says: string }
/** What drawing a line from `from` to `to` would do, or why it can't. */
export function landing(f: Flow, from: string, port: Port, to: string): Verdict {
  const a = stepOf(f, from), b = stepOf(f, to), no = (says: string): Verdict => ({ ok: false, how: "no", says });
  if (!a || !b) return no("That step was taken out");
  if (from === to) return no("A step can't come after itself");
  if (b.kind === "on") return no("Nothing goes before what sets it off");
  if (outOf(f, from, port).some((l) => l.to === to)) return no("Already connected");
  if (before(f, from).includes(to)) return no("It would go round and never end");
  if (before(f, to).includes(from)) return a.kind !== "run" || b.kind !== "run" || into(f, to).some((l) => l.from === from) ? no("It already comes after this")
    : b.prompt?.includes(`{{@${from}}}`) ? no("It already gets this answer") : { ok: true, how: "read", says: `Also gives it ${nameOf(f, a)}'s answer` };
  if (into(f, to).length) return { ok: true, how: "join", says: "Waits for both, then runs" };
  if (outOf(f, from, port).length) return { ok: true, how: "both", says: "Runs at the same time as the other" };
  return { ok: true, how: "next", says: `Runs after ${nameOf(f, a)}` };
}
const add = (prompt: string | undefined, token: string) => `${(prompt ?? "").trimEnd()}\n\n${token}`.trimStart();
/** What step `id` is given from `from` without being asked: the answer before it, or the main thing that came. */
const fed = (f: Flow, id: string) => (givers(f, id).some((g) => g.kind === "run") ? PREVIOUS : field(f));
const feed = (f: Flow, id: string, always: boolean): Flow => {
  const s = stepOf(f, id), token = fed(f, id);
  return s?.kind !== "run" || s.prompt?.includes(token) || (!always && s.prompt?.includes("{{")) ? f : { ...f, steps: f.steps.map((x) => (x.id === id ? { ...x, prompt: add(x.prompt, token) } : x)) };
};
export function connect(f: Flow, from: string, port: Port, to: string): Flow {
  const v = landing(f, from, port, to);
  if (!v.ok) return f;
  if (v.how === "read") return { ...f, steps: f.steps.map((x) => (x.id === to ? { ...x, prompt: add(x.prompt, `{{@${from}}}`) } : x)) };
  return feed({ ...f, lines: [...f.lines, { id: newId(f, "l"), from, port, to }] }, to, true); // what is connected is also given
}
export type Spot = { line: string } | { from: string; port: Port } | { at: [number, number] } | null;
/** Puts step `s` in: on a line between two, after a step's own output, or loose on the board. */
export function put(f: Flow, s: Step, spot: Spot): Flow {
  const steps = f.steps.some((x) => x.id === s.id) ? f.steps : [...f.steps, s];
  if (!spot) return { ...f, steps };
  if ("at" in spot) return { ...f, steps, at: { ...f.at, [s.id]: spot.at } };
  const l = "line" in spot ? f.lines.find((x) => x.id === spot.line) : undefined;
  const from = l ? l.from : "from" in spot ? spot.from : "", port = l ? l.port : "from" in spot ? spot.port : "";
  if (!from) return { ...f, steps };
  const one: Line = { id: newId(f, "l"), from, port, to: s.id };
  const lines = l ? f.lines.flatMap((x) => (x === l ? [one, { id: `${one.id}b`, from: s.id, port: portsOf(s)[0]!, to: l.to }] : [x])) : [...f.lines, one];
  return feed({ ...f, steps, lines }, s.id, false);
}
/** Takes step `id` out and closes the gap; words that stood for its answer stand for the one before. */
export function take(f: Flow, id: string, keep = false): Flow {
  if (id === "on") return f;
  const ins = into(f, id), outs = outOf(f, id).filter((l) => l.port !== "no"); // a split's "no" path is let go: it stays on the board, loose
  const lines = f.lines.filter((l) => l.from !== id && l.to !== id);
  for (const a of ins) for (const b of outs) if (!lines.some((l) => l.from === a.from && l.port === a.port && l.to === b.to)) lines.push({ id: newId({ ...f, lines }, "l"), from: a.from, port: a.port, to: b.to });
  const { [id]: _, ...at } = f.at;
  const next = { ...f, lines, at: keep ? f.at : at, steps: keep ? f.steps : f.steps.filter((s) => s.id !== id) };
  const swap = (t: string | null | undefined, now: string) => t?.split(`{{@${id}}}`).join(now) ?? t;
  return { ...next, steps: next.steps.map((s) => {
    const now = fed(next, s.id), c = s.check;
    const prompt = swap(s.prompt, now) ?? undefined, ask = swap(s.ask, now), check = c?.of === id ? { type: c.type, text: c.text } : c;
    return prompt === (s.prompt ?? undefined) && ask === s.ask && check === c ? s : { ...s, prompt, ask, check };
  }) };
}
export const move = (f: Flow, id: string, spot: Spot): Flow => {
  if (spot && "line" in spot) { const l = f.lines.find((x) => x.id === spot.line); if (!l || l.from === id || l.to === id) return f; }
  if (spot && "from" in spot && spot.from === id) return f;
  const out = take(f, id, true);
  return spot && "from" in spot && before(out, spot.from).includes(id) ? f : put(out, stepOf(out, id)!, spot);
};

// ── What is missing ──
/** What is still needed before it can run, as the app itself judges it (src-tauri triggers/flow.rs `missing`), then (`soft`) what it can run
 * with but was hardly meant. */
export function missing(f: Flow): { id?: string; says: string; soft?: boolean }[] {
  const out: { id?: string; says: string; soft?: boolean }[] = [], c = f.config, empty = (k: string) => !String(c[k] ?? "").trim();
  if (f.on === "folder" && empty("path")) out.push({ id: "on", says: "It needs a folder to watch" });
  if (f.on === "imap" && (empty("host") || empty("username"))) out.push({ id: "on", says: "It needs a mail server and an address" });
  if (f.on === "github" && empty("repo")) out.push({ id: "on", says: "It needs a repository" });
  for (const s of f.steps) {
    if (s.kind === "on") continue;
    const name = nameOf(f, s), prior = before(f, s.id);
    if (!into(f, s.id).length) out.push({ id: s.id, says: `${name} isn't connected` });
    else if (s.kind === "run" && !(s.prompt ?? "").trim()) out.push({ id: s.id, says: `${name} has nothing to do yet` });
    else if ((s.kind === "split" || s.check) && !s.check?.text.trim()) out.push({ id: s.id, says: `${name} has nothing to check for` });
    else if ([...(s.prompt ?? "").matchAll(TOKEN)].some((m) => m[1]![0] === "@" && !prior.includes(m[1]!.slice(1))) || (s.check?.of && !prior.includes(s.check.of))) out.push({ id: s.id, soft: true, says: `${name} reads an answer it no longer gets` });
  }
  return f.steps.some((s) => s.kind === "run") ? out : [...out, { says: "It has no steps yet" }];
}

// ── To and from what is stored ──
export const MOST = 8;
/** Why one more step of kind `k` can't be added, or null. */
export function full(f: Flow, k: Step["kind"]): string | null {
  const own = ownRun(f), n = f.steps.filter((s) => (k === "split" ? s.kind === "split" : (s.kind === "run" || s.kind === "ask") && s !== own)).length;
  return n < MOST ? null : k === "split" ? `At most ${MOST} splits in one automation` : `At most ${MOST + (own ? 1 : 0)} steps in one automation`;
}
export function fromTrigger(t: Pick<Trigger, "name" | "kind" | "config" | "prompt" | "runName" | "steps" | "zoneId" | "retries">, at: Record<string, [number, number]> = {}): Flow {
  const all = t.steps ?? [], own = !!t.prompt.trim() || !all.length, ids = ["on", own ? "s1" : "on", ...all.map((s, i) => s.id ?? `s${i + 2}`)];
  const words = (x: string | undefined) => (x ?? "").replace(/\{\{\s*steps\.(\d+)\s*\}\}/g, (m, n) => { const id = ids[+n]; return !id || id === "on" ? m : `{{@${id}}}`; });
  const check = (c: StepCondition | null | undefined): Check | null => (c ? { type: c.type, text: c.type === "model" ? c.question ?? "" : c.text ?? "", ...(c.step === undefined || c.step === null ? {} : { of: ids[c.step] ?? "on" }) } : null);
  const steps: Step[] = [{ id: "on", kind: "on", name: "" }], lines: Line[] = [];
  const line = (from: string, port: Port, to: string) => lines.push({ id: `l${lines.length}`, from, port, to });
  if (own) { steps.push({ id: "s1", kind: "run", name: t.runName ?? "", prompt: words(t.prompt), zone: null, check: null, ask: null }); line("on", "", "s1"); }
  all.forEach((s, i) => {
    const id = ids[i + 2]!, base = { id, name: s.name ?? "", check: check(s.if) };
    steps.push(s.type === "approval" ? { ...base, kind: "ask", ask: words(s.message) } : s.type === "split" ? { ...base, kind: "split" }
      : { ...base, kind: "run", prompt: words(s.prompt), zone: s.zoneId ?? null, ask: s.ask === undefined || s.ask === null ? null : words(s.ask), ...(s.retries === undefined || s.retries === null ? {} : { retries: s.retries }) });
    for (const l of s.after ?? [{ step: i + 1 }]) line(ids[l.step] ?? "on", l.answer ?? "", id);
  });
  return { name: t.name, on: t.kind, config: t.config ?? {}, zone: t.zoneId, retries: t.retries ?? 0, steps, lines, at };
}
/** The step that is the automation's own run: plain, straight after what sets it off. Anything more needs a step of its own. */
function ownRun(f: Flow): Step | undefined {
  const s = stepOf(f, "s1"), ins = into(f, "s1"), alone = f.steps.length <= 2;
  return s?.kind === "run" && !s.check && s.ask == null && ins.length === 1 && ins[0]!.from === "on" && (alone || !!s.prompt?.trim()) && !s.prompt?.includes(PREVIOUS) ? s : undefined;
}
/** The flow as the automation it is, the rest of `t` (its caps) as it was. Not its switch: as last read, that could turn back on
 * what was turned off since. */
export function toInput(f: Flow, t: Trigger): TriggerInput {
  const own = ownRun(f), rest = order(f).filter((s) => s.kind !== "on" && s !== own), nth = new Map<string, number>([["on", 0], ...(own ? [[own.id, 1] as [string, number]] : []), ...rest.map((s, i) => [s.id, i + 2] as [string, number])]);
  const words = (x: string | null | undefined) => (x ?? "").replace(/\{\{@([\w-]+)\}\}/g, (m, id) => (nth.has(id) ? `{{steps.${nth.get(id)}}}` : m));
  const zoneId = own?.zone ?? f.zone, retries = own?.retries ?? f.retries; // steps that went by the automation's own keep what they had
  const steps = rest.map((s, i): TriggerStep => {
    const n = i + 2, c = s.check, of = c?.of === undefined ? undefined : nth.get(c.of), step = of === undefined ? {} : { step: of };
    const links = into(f, s.id).map((l) => ({ step: nth.get(l.from)!, ...(l.port ? { answer: l.port } : {}) })).sort((a, b) => a.step - b.step);
    const plain = links.length === 1 && !links[0]!.answer && links[0]!.step === n - 1 && !(n === 2 && !own);
    const any = { id: s.id, ...(s.name.trim() ? { name: s.name.trim().slice(0, 80) } : {}), ...(plain ? {} : { after: links }), ...(c ? { if: (c.type === "model" ? { type: c.type, question: c.text, ...step } : { type: c.type, text: c.text, ...step }) as StepCondition } : {}) };
    if (s.kind === "split") return { type: "split", ...any };
    if (s.kind === "ask") return { type: "approval", ...any, message: words(s.ask) };
    const r = s.retries ?? (retries !== f.retries ? f.retries : undefined);
    return { type: "run", ...any, zoneId: s.zone ?? (zoneId !== f.zone ? f.zone : null), prompt: words(s.prompt), ...(r === undefined ? {} : { retries: r }), ...(s.ask == null ? {} : { ask: words(s.ask) }) };
  });
  return { id: t.id, name: f.name, kind: f.on, config: f.config, prompt: own ? words(own.prompt) : "", runName: own?.name.trim().slice(0, 80) ?? "", zoneId, retries, steps, projectId: t.projectId,
    maxPerHour: t.maxPerHour, backoffSeconds: t.backoffSeconds, dailyCapUsd: t.dailyCapUsd, carryOn: t.carryOn, catchUp: t.catchUp, ...(missing(f).some((m) => !m.soft) ? { unfinished: true } : {}) };
}

// ── Where steps go ──
export const NODE = { w: 260, h: 112, gx: 62, gy: 30, py: 56 };
/** How far down a step its output is: a split's Yes and No both under its header, so neither runs into its name or how it went. */
export const outY = (p: Port): number => NODE.py + (p === "yes" ? -2 : p === "no" ? 30 : 0);
/** The frame's band at its top, and the room round its steps. */
export const HEAD = 80;
const PAD = { x: 24, y: 24 };
/** Where the steps go when the flow lays itself out, from (0, 0). */
export function tidy(f: Flow): Record<string, [number, number]> {
  const loose = (s: Step) => s.kind !== "on" && !into(f, s.id).length && !outOf(f, s.id).length;
  const col = new Map<string, number>(), across = new Map<string, number>(), all = order(f).filter((s) => !loose(s));
  for (const s of all) col.set(s.id, Math.max(-1, ...into(f, s.id).map((l) => col.get(l.from) ?? 0)) + 1);
  const cols: string[][] = [];
  for (const s of all) (cols[col.get(s.id)!] ??= []).push(s.id);
  for (const ids of cols) {
    for (const id of ids) {
      const wants = into(f, id).map((l) => { const sib = portsOf(stepOf(f, l.from)!).flatMap((p) => outOf(f, l.from, p)); return across.get(l.from)! + sib.findIndex((x) => x.id === l.id) - (sib.length - 1) / 2; });
      across.set(id, wants.length ? wants.reduce((a, b) => a + b, 0) / wants.length : 0);
    }
    ids.sort((a, b) => across.get(a)! - across.get(b)!);
    const want = ids.map((id) => across.get(id)!);
    ids.forEach((id, i) => { if (i) across.set(id, Math.max(across.get(id)!, across.get(ids[i - 1]!)! + 1)); });
    const off = ids.reduce((s, id, i) => s + across.get(id)! - want[i]!, 0) / ids.length; // pushed apart evenly to both sides
    for (const id of ids) across.set(id, across.get(id)! - off);
  }
  // What is joined to nothing stands apart, under the rest.
  const end = Math.max(-1, ...across.values()) + 1;
  f.steps.filter(loose).forEach((s, i) => { all.push(s); col.set(s.id, i); across.set(s.id, end + 0.3); });
  const low = Math.min(0, ...across.values());
  return Object.fromEntries(all.map((s) => [s.id, [col.get(s.id)! * (NODE.w + NODE.gx), Math.round((across.get(s.id)! - low) * (NODE.h + NODE.gy))]]));
}
/** Where every step is, from the frame's corner: where it was put by hand, else beside the step before it; what would lie on
 * another moves along. */
export function places(f: Flow): Record<string, [number, number]> {
  const auto = tidy(f);
  for (const k in auto) auto[k] = [auto[k]![0] + PAD.x, auto[k]![1] + HEAD + PAD.y];
  if (!f.steps.some((s) => f.at[s.id])) return auto;
  const out: Record<string, [number, number]> = {}, over = (a: [number, number]) => Object.values(out).some((b) => Math.abs(a[0] - b[0]) < NODE.w && Math.abs(a[1] - b[1]) < NODE.h);
  for (const s of f.steps) { const p = f.at[s.id]; if (p?.every(Number.isFinite)) out[s.id] = [Math.max(16, p[0]), Math.max(HEAD + 8, p[1])]; }
  for (const s of [...order(f), ...f.steps]) {
    if (out[s.id]) continue;
    const from = into(f, s.id)[0]?.from, a = auto[s.id]!, p = from && out[from], b = from ? auto[from]! : a;
    const at: [number, number] = p ? [p[0] + a[0] - b[0], Math.max(HEAD + 8, p[1] + a[1] - b[1])] : [...a];
    while (over(at)) at[0] += NODE.w + NODE.gx;
    out[s.id] = at;
  }
  return out;
}
/** The size a frame needs for its steps to lie in it. */
export const needs = (at: Record<string, [number, number]>): [number, number] => [Math.max(560, ...Object.values(at).map((p) => p[0] + NODE.w)) + PAD.x + 16, Math.max(0, ...Object.values(at).map((p) => p[1] + NODE.h)) + PAD.y];
/** Where an arrow from step place `p` starts (the middle of its lower edge), as fractions of the frame. */
export const anchor = (f: { w: number; h: number }, p: [number, number]): [number, number] => [(p[0] + NODE.w / 2) / f.w, (p[1] + NODE.h) / f.h];

/** Right after step `id`: on its line when there is one way on, else a new way out of it. */
export function spotAfter(f: Flow, id: string, port: Port): Spot {
  const outs = outOf(f, id, port);
  return outs.length === 1 ? { line: outs[0]!.id } : { from: id, port };
}
/** Where a step goes when no place was named: after the one picked, else at the end. */
export function endSpot(f: Flow, sel: string | null): Spot {
  const last = (sel ? stepOf(f, sel) : undefined) ?? order(f).filter((s) => s.kind === "on" || into(f, s.id).length).at(-1);
  if (!last) return null;
  return spotAfter(f, last.id, portsOf(last).find((p) => !outOf(f, last.id, p).length) ?? portsOf(last)[0]!);
}
/** A spot as one word, for the page to find under the pointer, and back. */
export const spotKey = (s: Spot) => (!s ? "" : "line" in s ? `line ${s.line}` : "from" in s ? `from ${s.from} ${s.port}` : "");
export function spotOf(key?: string | null): Spot { const [k, a, b] = (key ?? "").split(" "); return k === "line" ? { line: a! } : k === "from" ? { from: a!, port: (b ?? "") as Port } : null; }
export function checkWords(f: Flow, s: Step): string {
  const c = s.check; if (!c) return "";
  const who = c.of === "on" ? "what set it off" : c.of ? `${nameOf(f, stepOf(f, c.of))}'s answer` : givers(f, s.id).some((g) => g.kind === "run") ? "the answer" : "what set it off";
  return c.type === "model" ? `a model says yes to "${c.text}"` : `${who} ${c.type === "contains" ? "says" : "doesn't say"} "${c.text || "…"}"`;
}
