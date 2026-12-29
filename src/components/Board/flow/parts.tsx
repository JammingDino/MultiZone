// What the board's flow and the phone's list share: a step's words, its editor, its results, and what can be added.
import { ErrorNote } from "@/components/common/ErrorNote";
import { liveChats } from "@/lib/archive";
import { memo, useEffect, useImperativeHandle, useMemo, useRef, useState } from "react";
import type { LucideIcon } from "lucide-react";
import { AlarmClock, CalendarDays, Check as Tick, Circle, CornerDownRight, ExternalLink, FilePlus2, Folder, Github, Hand, Mail, MessageSquare, PencilLine, RotateCcw, Search, Sparkles, Split, Trash2, Webhook, X } from "lucide-react";
import { Markdown } from "@/components/Renderers/Markdown";
import { SourceFields, hookUrl } from "@/components/Settings/AutomationSource";
import { Toggle } from "@/components/common/Toggle";
import type { CardState } from "@/lib/gridCards";
import type { TriggerInput, TriggerKind } from "@/lib/types";
import { useApp } from "@/store/app";
import { ReviewBody } from "../ReviewCards";
import type { AddCard, AddGroup, AddRow } from "../addMenu";
import { drawChip } from "../cardFace";
import { TOKEN, apart, before, checkWords, givable, givers, into, nameOf, newId, onWords, runId, stepOf, tokenWords, type Check, type Flow, type Step } from "./model";
import { nodeEl } from "./link";
import { got, type Did } from "./run";
import { COST_UNKNOWN, runCost } from "@/lib/goals";
import { didsOf, useDid, useF, useFlow, useRun } from "./store";

const ON_ICON: Record<TriggerKind, LucideIcon> = { imap: Mail, gmail: Mail, schedule: AlarmClock, folder: Folder, github: Github, calendar: CalendarDays, webhook: Webhook };
export const iconOf = (f: Flow, s: Step): LucideIcon => (s.kind === "on" ? ON_ICON[f.on] : s.kind === "split" ? Split : s.kind === "ask" ? Hand : Sparkles);
export const BTN = "fe-btn", MAIN = "fe-btn fe-main";

// ── How a step did ──
const TONE: Record<Did["state"], CardState> = { working: "working", done: "done", failed: "failed", waiting: "needs", skipped: "finished", off: "finished" };
export const toneOf = (d?: Did): CardState => (d ? TONE[d.state] : "idle");
export function Chip({ d }: { d?: Did }) {
  return d ? <span className="mz-gc-chip shrink-0" ref={(e) => { if (e) { drawChip(e, toneOf(d), d.word); if (d.state === "off" || d.state === "skipped") e.querySelector("path")?.setAttribute("d", "M4 8h8"); } }} /> : null;
}
/** The step's result, asking when its chat (or a helper of it) waits for a yes before something it wants to do. */
export function useStepDid(id: string): Did | undefined {
  const d = useDid(id), chat = d?.state === "working" ? d.chat : undefined;
  const asks = useApp((s) => (chat ? asking(s, chat)?.chat : undefined));
  return useMemo(() => (d && asks ? { ...d, state: "waiting" as const, word: "Asks you" } : d), [d, asks]);
}
/** The chat, `chat` itself or a helper of it, that has something to ask, and which kind. */
export function asking(s: ReturnType<typeof useApp.getState>, chat: string): { chat: string; kind: "approval" | "question" } | undefined {
  for (const c of [chat, ...s.chats.filter((x) => x.parentChatId === chat).map((x) => x.id)]) {
    if (s.pendingApprovalByChat[c]?.length) return { chat: c, kind: "approval" };
    if (s.questionsByChat[c]?.length) return { chat: c, kind: "question" };
  }
}
/** The zone step `s` runs in: its own, else the automation's, else the app's. */
const useZone = (s: Step) => { const own = useFlow((x) => x.flow.zone); return useApp((a) => { const id = s.zone ?? own ?? a.appSettings.baseZoneId; return a.zones.find((z) => z.id === id); }); };
export function ZoneName({ s }: { s: Step }) { const z = useZone(s); return z && s.kind === "run" ? <span className="fe-zone"><i style={{ background: z.accentColor || "currentColor" }} />{z.name}</span> : null; }
export const useZoneColour = (s: Step) => { const z = useZone(s); return s.kind === "run" ? z?.accentColor || undefined : undefined; };

// ── A prompt, with the answers it is given as pills ──
function pieces(text: string): (string | { token: string })[] {
  const out: (string | { token: string })[] = []; let at = 0;
  for (const m of text.matchAll(TOKEN)) { if (m.index > at) out.push(text.slice(at, m.index)); out.push({ token: m[0] }); at = m.index + m[0].length; }
  if (at < text.length) out.push(text.slice(at));
  return out;
}
/** The words of a prompt at rest, on as few lines as they need. */
export function Pills({ text, at }: { text: string; at: string }) {
  const f = useFlow((s) => s.flow);
  return <>{pieces(text.replace(/\n+/g, " ")).map((p, i) => (typeof p === "string" ? <span key={i}>{p}</span> : <span key={i} className="fe-pill">{tokenWords(f, p.token, at)}</span>))}</>;
}
interface PromptHandle { insert: (token: string) => void }
/** A prompt as it is typed: plain words, and pills that go in and out whole. */
function PromptEditor({ id, value, onChange, handle }: { id: string; value: string; onChange: (v: string) => void; handle: React.Ref<PromptHandle> }) {
  const F = useF(), el = useRef<HTMLDivElement>(null), caret = useRef<Range | null>(null), last = useRef<string | null>(null);
  const read = () => { let t = ""; const walk = (n: Node) => { for (const c of n.childNodes) { if (c instanceof HTMLElement && c.dataset.token) t += c.dataset.token; else if (c.nodeName === "BR") { if (c.nextSibling) t += "\n"; } else if (c.nodeType === 3) t += c.textContent; else { if (t && !t.endsWith("\n")) t += "\n"; walk(c); } } }; walk(el.current!); return t; };
  const pill = (token: string) => { const s = document.createElement("span"); s.className = "fe-pill"; s.contentEditable = "false"; s.dataset.token = token; s.textContent = tokenWords(F.get().flow, token, id); return s; };
  const keep = () => { const s = getSelection(); if (s?.rangeCount && el.current?.contains(s.anchorNode)) caret.current = s.getRangeAt(0).cloneRange(); };
  const tell = () => {
    // The line break goes in beside the pill, so the caret stays with what is being typed.
    const fix = apart(last.current ?? value, read()), p = fix && el.current!.querySelector(`[data-token="${fix.token}"]`);
    if (fix?.before) p?.before("\n\n");
    if (fix?.after) p?.after("\n\n");
    last.current = read(); onChange(last.current); keep();
  };
  // Built again only when the words changed elsewhere (an undo, a pill put in or taken out): never under the caret.
  useEffect(() => { if (value === last.current) return; last.current = value; el.current!.replaceChildren(...pieces(value).map((p) => (typeof p === "string" ? document.createTextNode(p) : pill(p.token)))); caret.current = null; }, [id, value]); // eslint-disable-line react-hooks/exhaustive-deps
  useImperativeHandle(handle, () => ({ insert: (token) => {
    const e = el.current!, r = caret.current ?? document.createRange();
    if (!caret.current) { r.selectNodeContents(e); r.collapse(false); if (read() && !/\s$/.test(read())) { const nl = document.createTextNode("\n"); r.insertNode(nl); r.setStartAfter(nl); } }
    r.deleteContents(); const p = pill(token); r.insertNode(p); r.setStartAfter(p); r.collapse(true);
    e.focus({ preventScroll: true }); const s = getSelection()!; s.removeAllRanges(); s.addRange(r); tell();
  } }));
  return <div ref={el} className="fe-prompt" role="textbox" aria-multiline aria-label="What it does" data-empty={value ? undefined : "What should it do?"} contentEditable="plaintext-only" suppressContentEditableWarning spellCheck={false} onInput={tell} onKeyUp={keep} onPointerUp={keep} onBlur={keep} />;
}

// ── The editor, open where the step sits ──
const Row = ({ label, children }: { label: string; children: React.ReactNode }) => <div className="fe-row"><span className="fe-label">{label}</span><div className="fe-val">{children}</div></div>;
const Pick = ({ value, onChange, label, children }: { value: string; onChange: (v: string) => void; label: string; children: React.ReactNode }) => <select className="fe-in" aria-label={label} value={value} onChange={(e) => onChange(e.target.value)}>{children}</select>;
function ZonePick({ value, same, onChange }: { value: string | null | undefined; same: string; onChange: (v: string | null) => void }) {
  const zones = useApp((s) => s.zones);
  return <Pick label="Zone" value={value ?? ""} onChange={(v) => onChange(v || null)}><option value="">{same}</option>{value && !zones.some((z) => z.id === value) && <option value={value}>A deleted zone</option>}{zones.map((z) => <option key={z.id} value={z.id}>{z.name}</option>)}</Pick>;
}

/** Words that may run over lines, in a box that grows with them (`rows` where it can't). Enter does what it did on one line: nothing. Shift+Enter starts a line. */
const Lines = (p: React.TextareaHTMLAttributes<HTMLTextAreaElement> & { value: string }) => <textarea rows={p.value.split("\n").length} {...p} className="fe-in fe-grow fe-multi" onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) e.preventDefault(); }} />;

function CheckEditor({ s }: { s: Step }) {
  const F = useF(), f = useFlow((x) => x.flow), c = s.check ?? { type: "contains" as const, text: "" }, set = (p: Partial<Check>) => F.setStep(s.id, { check: { ...c, ...p } }, "check");
  const near = givers(f, s.id), others = before(f, s.id).map((b) => stepOf(f, b)!).filter((b) => (b.kind === "run" || b.kind === "on") && !(near.length === 1 && near[0] === b));
  const what = near.some((g) => g.kind === "run") ? "the answer" : "what set it off";
  return (
    <div className="fe-check">
      {others.length > 0 && <Pick label="Whose words" value={c.of ?? ""} onChange={(v) => set({ of: v || undefined })}><option value="">{near.length === 1 && near[0]!.kind === "run" ? `${nameOf(f, near[0])}: answer` : what.replace(/^./, (x) => x.toUpperCase())}</option>{others.map((o) => <option key={o.id} value={o.id}>{o.kind === "on" ? "What set it off" : `${nameOf(f, o)}: answer`}</option>)}</Pick>}
      <Pick label="What to check" value={c.type} onChange={(v) => set({ type: v as Check["type"] })}>
        <option value="contains">{others.length ? "says" : `${what} says`}</option><option value="notContains">{others.length ? "doesn't say" : `${what} doesn't say`}</option><option value="model">a model says yes to</option>
      </Pick>
      <Lines aria-label={c.type === "model" ? "Question" : "Words to look for"} placeholder={c.type === "model" ? "Is it urgent?" : "urgent"} value={c.text} onChange={(e) => set({ text: e.target.value })} />
    </div>
  );
}

export function StepEditor({ s }: { s: Step }) {
  const F = useF(), own = useFlow((x) => x.flow.retries), n = useFlow((x) => into(x.flow, s.id).length);
  if (s.kind === "on") return <><OnEditor /><Foot s={s} /></>;
  const meets = n > 1 && <p className="fe-hint">{n === 2 ? "Two" : n} paths meet here. It waits for {n === 2 ? "both" : "all of them"}; one that went another way is not waited for.</p>;
  if (s.kind === "split") return <><Row label="Yes if"><CheckEditor s={s} /></Row><p className="fe-hint">Yes goes one way, no the other. Both can meet again later.</p>{meets}<Result id={s.id} /><Foot s={s} /></>;
  const only = <div className="fe-row"><span className="fe-label">Only if</span><div className="fe-val"><Toggle label="Only if" checked={!!s.check} onChange={(v) => F.setStep(s.id, { check: v ? { type: "contains", text: "" } : null })} />{s.check ? <CheckEditor s={s} /> : <span className="fe-hint">{s.kind === "ask" ? "Asks every time" : "Runs every time"}</span>}</div></div>;
  if (s.kind === "ask") return <><Row label="It asks"><Lines aria-label="What it asks" placeholder="Shall I go on?" value={s.ask ?? ""} onChange={(e) => F.setStep(s.id, { ask: e.target.value }, "ask")} /></Row><p className="fe-hint">It waits for your yes, and hands on what it was given.</p>{only}{meets}<Result id={s.id} /><Foot s={s} /></>;
  return (
    <>
      <Prompt s={s} />
      <Row label="Zone"><ZonePick value={s.zone} same="The automation's zone" onChange={(zone) => F.setStep(s.id, { zone })} /></Row>
      {only}
      <div className="fe-row"><span className="fe-label">Ask me first</span><div className="fe-val"><Toggle label="Ask me first" checked={s.ask != null} onChange={(v) => F.setStep(s.id, { ask: v ? "Shall I go on?" : null })} />
        {s.ask != null ? <Lines aria-label="What it asks" value={s.ask} onChange={(e) => F.setStep(s.id, { ask: e.target.value }, "ask")} /> : <span className="fe-hint">Runs without asking</span>}</div></div>
      <Row label="If it fails"><Pick label="If it fails" value={String(s.retries ?? own)} onChange={(v) => F.setStep(s.id, { retries: +v })}><option value="0">Stop</option>{[1, 2, 3, 4, 5].map((k) => <option key={k} value={k}>Try again {k === 1 ? "once" : `${k} times`}, then stop</option>)}</Pick></Row>
      {meets}
      <Result id={s.id} />
      <Foot s={s} />
    </>
  );
}
/** What the step does, and what it can be given: press one to put it in at the caret, press again to take it out. */
function Prompt({ s }: { s: Step }) {
  const F = useF(), f = useFlow((x) => x.flow), h = useRef<PromptHandle>(null), give = useMemo(() => givable(f, s.id), [f, s.id]), p = s.prompt ?? "";
  return (
    <div className="fe-does">
      <PromptEditor id={s.id} handle={h} value={p} onChange={(v) => F.setStep(s.id, { prompt: v }, "prompt")} />
      {give.length > 0 && <div className="fe-give" role="group" aria-label="What it gets">
        <span className="fe-label">Gets</span>
        {give.map((g) => { const on = p.includes(g.token); return (
          <button key={g.token} type="button" className="fe-giv" aria-pressed={on} title={on ? `Stop giving it ${g.words}` : `Give it ${g.words}`} onPointerDown={(e) => e.preventDefault()}
            onClick={() => (on ? F.setStep(s.id, { prompt: p.split(g.token).join("").replace(/\n{3,}/g, "\n\n").trimEnd() }) : h.current?.insert(g.token))}>
            {on ? <Tick size={12} /> : <span aria-hidden>+</span>}{g.words}</button>); })}
      </div>}
    </div>
  );
}
/** What it comes after: press one to take that line away. */
function After({ s }: { s: Step }) {
  const F = useF(), f = useFlow((x) => x.flow), ls = into(f, s.id);
  return <Row label="Comes after">{ls.length ? ls.map((l) => { const n = nameOf(f, stepOf(f, l.from)) + (l.port ? `, ${l.port}` : ""); return <button key={l.id} type="button" className="fe-giv" aria-label={`Stop it coming after ${n}`} title="Take this line away" onClick={() => F.cut(l.id)}>{n}<X size={12} /></button>; }) : <span className="fe-hint">Nothing. Drag a line to it from another step</span>}</Row>;
}
function Foot({ s }: { s: Step }) {
  const F = useF();
  return <>
    {s.kind !== "on" && <After s={s} />}
    <div className="fe-foot">
      {s.kind !== "on" && <button type="button" className={BTN} onClick={() => { const prev = into(F.get().flow, s.id)[0]?.from; F.takeOut(s.id); if (prev) requestAnimationFrame(() => nodeEl(F, prev)?.focus({ preventScroll: true })); /* or the next button gets the keys, "Stop here" among them */ }}><Trash2 size={14} />Take out</button>}<span className="fe-grow" />
      <button type="button" className={MAIN} onClick={() => { F.set({ open: null }); void F.save(); }}>Done</button>
    </div>
  </>;
}
/** A password typed and not saved yet, for when its box goes while the step is still open (the board moved away from it). */
const typedPw = new WeakMap<object, string>();
function OnEditor() {
  const F = useF(), t = useFlow((x) => x.t)!, f = useFlow((x) => x.flow), api = useApp((s) => s.appSettings), [pw, setPw] = useState(typedPw.get(F) ?? "");
  const last = useRef(pw); last.current = pw;
  useEffect(() => { typedPw.delete(F); return () => { if (last.current && F.get().open === "on") typedPw.set(F, last.current); else if (last.current) void F.save({ password: last.current }); }; }, [F]); // Done and Escape keep it, as they keep every other field
  const draft: Pick<TriggerInput, "id" | "kind" | "config" | "password" | "newToken"> = { id: t.hasPassword || f.on === "webhook" ? t.id : undefined, kind: f.on, config: f.config, password: pw };
  return (
    <>
      <p className="fe-hint">{onWords(f)}</p>
      <div className="fe-source">
        <SourceFields draft={draft} setConfig={(p) => F.change((x) => ({ ...x, config: { ...x.config, ...p } }), `on:${Object.keys(p).join()}`)}
          set={(p) => { if (p.newToken) F.set({ ask: { words: "Make a new address? The old one stops working.", yes: "Make a new one", run: () => { F.set({ ask: null }); void F.save({ newToken: true }); } } }); else if (p.password !== undefined) setPw(p.password); }} />
        {pw && <div className="fe-acts"><button type="button" className={MAIN} onClick={() => { void F.save({ password: pw }); setPw(""); }}>Save the password</button></div>}
        {f.on === "webhook" && t.hookPath && <p className="fe-hint fe-hook" title="POST here">{hookUrl(t, api)}</p>}
      </div>
      <Row label="Zone"><ZonePick value={f.zone} same="The app's own" onChange={(zone) => F.change((x) => ({ ...x, zone }))} /></Row>
      <p className="fe-hint">Runs an hour, the day's limit and what happens after a close are in <button type="button" className="fe-linkish" onClick={() => { useApp.setState({ settingsTab: "automations" }); useApp.getState().openSettings(); }}>Settings, Automations</button>.</p>
    </>
  );
}

// ── What went in and came out ──
export const plain = (t: string) => t.replace(/```[\s\S]*?(```|$)/g, " ").replace(/\*\*|`/g, "").replace(/\|[-| ]+\|/g, " ").replace(/[*`#>|]|^- /gm, " ").replace(/\s+/g, " ").trim();
/** What can be answered or tried again from step `id`: its own question, a cut-off run, a failure, or its chat asking before it does something. */
export function Acts({ id, d, whole }: { id: string; d?: Did; /** the step is open: its chat's own question is answered in it */ whole?: boolean }) {
  const F = useF(), run = useRun(), ask = useApp((s) => (d?.state === "waiting" && !d.asks && d.chat ? asking(s, d.chat) : undefined)?.kind);
  const B = (cls: string, words: React.ReactNode, go: () => void) => <button type="button" className={cls} onClick={(e) => { e.stopPropagation(); nodeEl(F, id)?.focus({ preventScroll: true }); /* the button goes with the press: the keys stay on its step */ go(); }}>{words}</button>;
  if (d?.state === "failed" && run?.status === "failed") return <div className="fe-acts">{B(MAIN, <><RotateCcw size={14} />Retry from here</>, F.retry)}</div>;
  if (d?.state !== "waiting") return null;
  if (d.asks) return <div className="fe-acts">{B(MAIN, <><Tick size={14} />{d.cut ? "Carry on" : "Go ahead"}</>, () => F.answer(d, true))}{d.cut?.canRepeat && B(BTN, "Do it again", () => F.answer(d, true, true))}{B(BTN, "Stop here", () => F.answer(d, false))}</div>;
  return ask && !whole ? <div className="fe-acts">{B(MAIN, <><Hand size={14} />See what it asks</>, () => F.set({ open: id, sel: id }))}</div> : null;
}
/** The chat's own question before it sends, writes or runs something, answered here. */
function ChatAsks({ chat }: { chat: string }) {
  const who = useApp((s) => asking(s, chat)?.chat), kind = useApp((s) => asking(s, chat)?.kind);
  return who && kind ? <div className="fe-review"><ReviewBody kind={kind} chat={who} card={null} settled={() => {}} /></div> : null;
}
export const Said = memo(({ text }: { text: string }) => <div className="fe-said"><Markdown source={text} fontSize="13px" plainTables /></div>);
/** What the step was given in the run that is shown, each by its name. */
function Got({ id }: { id: string }) {
  const f = useFlow((s) => s.flow), r = useRun(), s = stepOf(f, id), dids = r && didsOf(r), all = r && s && dids?.[id] ? got(f, r, dids, s) : [];
  return !all.length ? null : <details className="fe-io"><summary>Went in</summary>{all.map((g) => <div key={g.words} className="fe-got"><span className="fe-label">{g.words}</span><Said text={g.text} /></div>)}</details>;
}
export function Result({ id, bare }: { id: string; bare?: boolean }) {
  const F = useF(), d = useStepDid(id), run = useDid(id);
  if (!d) return null;
  return (
    <div className="fe-result" data-tone={toneOf(d)} data-bare={bare || undefined}>
      {!bare && <div className="fe-result-head"><span className="fe-label">In this run</span><Chip d={d} />{runCost(d.cost) && <span className="fe-hint" title={d.cost.unpriced ? COST_UNKNOWN : undefined}>{runCost(d.cost)}</span>}{d.tries > 1 && <span className="fe-hint">{d.tries} tries</span>}<span className="fe-grow" />{d.chat && <button type="button" className="fe-linkish" onClick={() => F.openChat(d.chat!)}><ExternalLink size={12} /> Open the chat</button>}</div>}
      {(d.asks || (d.asked && !bare)) && <p className="fe-asks"><Hand size={14} /><span>{d.asks ?? d.asked}</span></p>}
      {d.raw ? <ErrorNote error={d.raw} said className="fe-err" /> : d.error && <p className="fe-err">{d.error}</p>}
      {run?.state === "working" && run.chat && <ChatAsks chat={run.chat} />}
      <Acts id={id} d={d} whole />
      <Got id={id} />
      {d.out && id !== "on" && <details className="fe-io" open={!bare}><summary>{bare ? <span className="fe-peek">{plain(d.out)}</span> : "Came out"}</summary><Said text={d.out} /></details>}
      {d.note && <p className="fe-hint">{d.note}</p>}
      {bare && d.chat && <button type="button" className="fe-linkish" onClick={() => F.openChat(d.chat!)}><ExternalLink size={12} /> Open the chat</button>}
    </div>
  );
}

// ── What can be added ──
const READY: [string, string, LucideIcon, string, string][] = [
  ["sum", "Sum it up", CornerDownRight, "In a few lines", "Say in two lines what matters in this."],
  ["look", "Look it up", Search, "On the web, with links", "Look this up on the web and say what you found, with links."],
  ["write", "Write something", PencilLine, "A reply, a plan, a note", "Write a short reply to this."],
  ["save", "Save to a file", FilePlus2, "In the project's folder", "Save this as a file, under a clear name."],
];
/** Everything that can go in a flow; `chats`: its answer can also go into a chat of the board. */
export function adds(chats: boolean): AddGroup[] {
  const s = useApp.getState();
  return [
    { title: "Do something", cards: [
      { key: "zone", label: "Ask a zone", Icon: Sparkles, blurb: "You say what it does", pick: { title: "Which zone", none: "No zones yet", rows: s.zones.map((z) => ({ id: z.id, label: z.name, Icon: Circle })) } },
      ...READY.map(([key, label, Icon, blurb]) => ({ key, label, Icon, blurb })),
    ] },
    { title: "Decide", cards: [
      { key: "split", label: "Split in two", Icon: Split, blurb: "Yes goes one way, no the other" },
      { key: "ask", label: "Ask you", Icon: Hand, blurb: "It waits for your yes" },
    ] },
    ...(chats ? [{ title: "Pass it on", cards: [{ key: "chat", label: "Hand to a chat", Icon: MessageSquare, blurb: "It gets the answer and replies", pick: { title: "Which chat", none: "No chats yet", rows: liveChats(s.chats, s.projects).filter((c) => !c.parentChatId).sort((a, b) => b.updatedAt - a.updatedAt).map((c) => ({ id: c.id, label: c.title || "Untitled chat" })) } }] }] : []),
  ];
}
export function stepFrom(f: Flow, c: AddCard, row?: AddRow): Step {
  const r = READY.find((x) => x[0] === c.key), base = { name: "", check: null, ask: null, zone: null };
  if (c.key === "split") return { ...base, id: newId(f), kind: "split", check: { type: "contains", text: "" } };
  if (c.key === "ask") return { ...base, id: newId(f), kind: "ask", ask: "Shall I go on?" };
  return { ...base, id: runId(f), kind: "run", ...(r ? { name: r[1], prompt: r[4] } : { prompt: "", zone: row?.id ?? null }) };
}

/** A step's words at rest, one after the other: its zone, its check, that it asks. */
export function Badges({ s }: { s: Step }) {
  const f = useFlow((x) => x.flow);
  return (
    <span className="fe-badges">
      <ZoneName s={s} />
      {s.kind !== "split" && s.check && <span className="fe-badge" title={checkWords(f, s)}>Only if</span>}
      {s.kind === "run" && s.ask != null && <span className="fe-badge" title={s.ask}><Hand size={12} />Asks first</span>}
    </span>
  );
}
export const sayStep = (f: Flow, s: Step) => (s.kind === "on" ? onWords(f) : s.kind === "split" ? checkWords(f, s) : s.kind === "ask" ? s.ask || "Shall I go on?" : "");
