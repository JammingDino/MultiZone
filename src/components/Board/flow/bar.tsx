// What is true of the whole flow, at a glance: on or off, what sets it off, today's spend, the last runs. And what waits for a yes.
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ChevronDown, Play, Plus, Redo2, Square, Undo2, WandSparkles, X, Zap } from "lucide-react";
import { Popover } from "@/components/common/Popover";
import { Toggle } from "@/components/common/Toggle";
import { useDismissOnEscape } from "@/lib/useDismissOnEscape";
import { IS_MAC } from "@/lib/shortcuts";
import { useMinute } from "@/lib/today";
import { replyWords } from "@/lib/errors";
import { cardScale } from "@/store/app";
import type { TriggerRun } from "@/lib/types";
import { newAlso } from "@/lib/triggerSwitch";
import { whoseTime } from "@/lib/automationRows";
import { NO_PRICE, costText, runCost, spentToday } from "@/lib/goals";
import { GoneNote } from "@/components/Settings/controls";
import { AddPanel } from "../AddPanel";
import { RUN_WORD } from "../chatCards";
import { ON, endSpot, onWords, stepOf } from "./model";
import { BTN, MAIN, adds, stepFrom } from "./parts";
import { lastAt, openAdd } from "./link";
import { eventLine, isResting } from "./run";
import { useF, useFlow, useRun, type FlowApi } from "./store";

const money = (n: number) => `$${n.toFixed(2)}`;
const ago = (t: number) => { const m = Math.round((Date.now() - t) / 60_000); return m < 1 ? "just now" : m < 60 ? `${m} min ago` : m < 1440 ? `${Math.round(m / 60)} h ago` : `${Math.round(m / 1440)} d ago`; };
const TONE: Partial<Record<TriggerRun["status"], string>> = { failed: "failed", stopped: "failed", waiting: "needs", running: "working" };

/** A bar wider than the window keeps its two ends in the part you see, so Run once is never out of reach. Off a pan (no layout is
 * read while the board moves), and never into less than 340 px. */
function useInView(on: boolean) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const e = ref.current; if (!on || !e) return;
    let t = 0;
    const io = new IntersectionObserver((all) => {
      clearTimeout(t); t = window.setTimeout(() => {
        const { boundingClientRect: b, intersectionRect: v } = all.at(-1)!, room = Math.max(0, b.width - 340);
        const l = v.width ? Math.min(room, v.left - b.left) : 0, r = v.width ? Math.min(room - l, b.right - v.right) : 0;
        e.style.paddingLeft = l > 2 ? `${l + 10}px` : ""; e.style.paddingRight = r > 2 ? `${r + 10}px` : "";
      }, 250);
    }, { threshold: Array.from({ length: 101 }, (_, i) => i / 100) });
    io.observe(e); return () => { io.disconnect(); clearTimeout(t); };
  }, [on]);
  return ref;
}

/** `rows`: how much of it there is room for. 2: all of it, 1: what is used most. */
export function FlowBar({ rows, phone, tidy }: { rows: 1 | 2; phone?: boolean; tidy?: () => void }) {
  const F = useF(), s = useFlow((x) => x), { t, flow: f, runs } = s, run = useRun(), wrong = useMemo(F.wrong, [f, t, F])[0];
  const bar = useInView(!phone && !!t);
  useMinute(runs.length > 0);
  if (!t) return null;
  const cap = t.dailyCapUsd, on = t.enabled;
  const still = (!s.back.length && !s.fwd.length && !Object.keys(f.at).length) || undefined; // nothing to undo, redo or tidy yet: together, so none of them moves under the hand
  const tools = <>
    {!phone && <button type="button" className="fe-tool" title="Add a step (N on a step)" onClick={(e) => { const r = e.currentTarget.getBoundingClientRect(); if (s.adding) F.set({ adding: null }); else openAdd(F, endSpot(f, s.open ?? s.sel), r.left, r.bottom + 30); }}><Plus size={16} />Add</button>}
    {tidy && <button type="button" className="fe-tool" data-idle={still} aria-label="Tidy" title="Tidy: lay the steps out again" disabled={!Object.keys(f.at).length} onClick={tidy}><WandSparkles size={16} /></button>}
    <button type="button" className="fe-tool" data-idle={still} aria-label="Undo" title="Undo (Ctrl+Z)" disabled={!s.back.length} onClick={F.undo}><Undo2 size={16} /></button>
    <button type="button" className="fe-tool" data-idle={still} aria-label="Redo" title="Redo (Ctrl+Shift+Z)" disabled={!s.fwd.length} onClick={F.redo}><Redo2 size={16} /></button>
  </>;
  return (
    <div ref={bar} role="group" aria-label="The whole automation" className="fe-bar">
      <div className="fe-bar-row">
        <Zap size={16} className="fe-zap" aria-hidden />
        <input className="fe-flowname" type="text" aria-label="Name of the automation" value={f.name} style={{ width: `${Math.max(8, f.name.length + 2)}ch` }} onChange={(e) => F.change((x) => ({ ...x, name: e.target.value }), "flow-name")} />
        <span className="fe-onoff" data-on={on || undefined}><Toggle label={on ? "On: turn it off" : "Off: turn it on"} checked={on} onChange={(v) => F.turn(v, onWords(f))} /><b>{on ? "On" : "Off"}</b></span>
        {!phone && <span className="fe-sets" title={onWords(f)}>{onWords(f)}</span>}
        <span className="fe-grow" />
        {tools}
        {!phone && <RunOnce />}
      </div>
      {rows === 2 && <div className="fe-bar-row fe-bar-2">
        {phone && <span className="fe-sets">{onWords(f)}{whoseTime(t)}</span>}
        <span className="fe-spend" title={cap != null ? `Spent today: ${costText(t.spentTodayUsd, t.unpriced, money)} of ${money(cap)}. At the limit it turns itself off.${t.unpriced ? ` ${NO_PRICE}.` : ""}` : "Spent today. It has no limit for a day: set one in Settings, Automations"}>
          {cap != null && cap > 0 && <span className="fe-meter" aria-hidden><i style={{ width: `${Math.min(1, t.spentTodayUsd / cap) * 100}%` }} data-near={t.spentTodayUsd / cap > 0.8 || undefined} /></span>}{spentToday(t, money)}</span>
        <span className="fe-last"><span className="fe-label">Last runs</span>{runs.length ? <span className="mz-auto-dots">{[...runs].reverse().map((r) => { const it = r.id === run?.id, says = `${ago(r.firedAt)}: ${RUN_WORD[r.status] ?? r.status}`; return <button key={r.id} type="button" className="mz-auto-dot" data-s={r.status} data-on={it ? "1" : undefined} aria-label={`Run ${says}${it ? " (shown)" : ""}`} title={says} onClick={() => F.set({ shown: it ? null : r.id })} />; })}</span> : <span>none yet</span>}</span>
        {run && <Now run={run} />}
        {!phone && <span className="fe-grow" />}
        {wrong ? <button type="button" className="fe-wrong" onClick={() => wrong.id && stepOf(f, wrong.id) && F.set({ sel: wrong.id, open: wrong.id })}>{wrong.says}</button> : t.lastError && !run ? <span className="fe-err fe-cut" title={t.lastError}>{replyWords(t.lastError)}</span> : null}
      </div>}
    </div>
  );
}
/** The run that is shown: how it went, when, with what, and a way to stop it. */
function Now({ run }: { run: TriggerRun }) {
  const F = useF(), f = useFlow((s) => s.flow), what = eventLine(f, run), rests = isResting(run);
  return <span className="fe-now" data-tone={TONE[rests ? "waiting" : run.status] ?? "done"} role="status" title={run.error ?? run.queuedFor ?? undefined}><b>{rests ? "Waiting" : RUN_WORD[run.status] ?? run.status}</b>
    <span className="fe-cut">{run.queuedFor ?? [ago(run.firedAt), what, runCost(run)].filter(Boolean).join(", ")}</span>
    {run.status === "running" && <button type="button" className="fe-x" aria-label="Stop this run" title="Stop this run" onClick={F.stop}><Square size={11} fill="currentColor" /></button>}
    <button type="button" className="fe-x" aria-label="Hide this run" title="Hide this run" onClick={() => F.set({ shown: null })}><X size={13} /></button></span>;
}

/** Runs it once, now and for real, with test data: that of an earlier run, or typed. */
export function RunOnce() {
  const F = useF(), f = useFlow((s) => s.flow), runs = useFlow((s) => s.runs), test = useFlow((s) => s.test), pick = useRef<HTMLSpanElement>(null), [open, setOpen] = useState(false), [typed, setTyped] = useState<Record<string, string>>({});
  const asks = f.on !== "schedule", fields = ON[f.on].gives.filter(([k]) => f.on !== "folder" || k === "path");
  const seen = new Set<string>(), old = runs.filter((r) => { const k = eventLine(f, r); return k && !seen.has(k) && !!seen.add(k); }).slice(0, 5);
  const go = (label: string, event: Record<string, unknown>) => { setOpen(false); F.set({ test: { label, event } }); F.runOnce(event); };
  const run = () => (!asks ? F.runOnce() : test ? F.runOnce(test.event) : setOpen(true));
  const type = () => {
    const ev: Record<string, unknown> = { ...typed };
    if (f.on === "folder") Object.assign(ev, { name: (typed.path ?? "").split(/[\\/]/).at(-1), change: "created" });
    if (f.on === "webhook") try { ev.json = JSON.parse(typed.body ?? ""); } catch { /* plain words */ }
    go(Object.values(typed).find(Boolean)!.slice(0, 40), ev);
  };
  return (
    <span className="fe-runs" ref={pick}>
      <button type="button" className={`${MAIN} fe-runbtn`} onClick={(e) => { if (e.detail < 2) run(); /* a double click is one run: each spends */ }} title={`Run it once now${test ? `, with "${test.label}"` : ""}. It really runs, and spends (Ctrl+Enter)`}><Play size={14} />Run once</button>
      {asks && <button type="button" className={`${MAIN} fe-caret`} aria-label="Choose the test data" aria-expanded={open} onClick={() => setOpen(!open)}><ChevronDown size={15} /></button>}
      <Popover open={open} onClose={() => setOpen(false)} anchorRef={pick} align="end" className="fe fe-pop fe-menu">
        <div>
          {old.length > 0 && <><p className="fe-label">Run it with what came before</p>
            {old.map((r) => { const { trigger: _, ...event } = r.event ?? {}, label = eventLine(f, r); return <button key={r.id} type="button" className="fe-old" aria-pressed={test?.label === label} onClick={() => go(label, event)}>{label}<span className="fe-hint">{ago(r.firedAt)}{event.from ? `, from ${String(event.from)}` : ""}</span></button>; })}</>}
          <p className="fe-label">{old.length ? "Or type something" : "Type what it should run with"}</p>
          <form className="fe-typed" onSubmit={(e) => { e.preventDefault(); type(); }}>{fields.map(([k, words]) => k === "body" || k === "description" ? <textarea key={k} className="fe-in" rows={3} aria-label={words} placeholder={words} value={typed[k] ?? ""} onChange={(e) => setTyped({ ...typed, [k]: e.target.value })} />
            : <input key={k} className="fe-in" type="text" aria-label={words} placeholder={f.on === "folder" ? `A file on your computer, ${IS_MAC ? "/Users/me/Scans/bill.pdf" : "C:\\Users\\me\\Scans\\bill.pdf"}` : words} value={typed[k] ?? ""} onChange={(e) => setTyped({ ...typed, [k]: e.target.value })} />)}
            <button type="submit" className={MAIN} disabled={!Object.values(typed).some((v) => v.trim())}><Play size={14} />Run it with this</button></form>
          <p className="fe-hint">It really runs, and spends. It asks you before anything that sends or writes.</p>
        </div>
      </Popover>
    </span>
  );
}

/** Asks before anything that spends more, beside what was pressed; and says what was done, with a way back. */
/** What an automation says that was deleted elsewhere while it was open here, as its form in Settings does. */
export function Gone() {
  const F = useF(), was = useFlow((s) => s.was);
  return was && <div className="fe-gone"><GoneNote show also={newAlso(was.kind)} /><button type="button" className={MAIN} onClick={F.asNew}>Save as new</button></div>;
}

export function Asks({ phone }: { phone?: boolean }) {
  const F = useF(), ask = useFlow((s) => s.ask), note = useFlow((s) => s.note), yes = useRef<HTMLButtonElement>(null), from = useRef<Element | null>(null), box = useRef<HTMLDivElement>(null);
  const no = () => F.set({ ask: null });
  useDismissOnEscape(!!ask, no);
  useEffect(() => { if (ask) { from.current = document.activeElement; yes.current?.focus(); } else if (from.current instanceof HTMLElement && from.current.isConnected) { if (!document.activeElement || document.activeElement === document.body) from.current.focus({ preventScroll: true }); from.current = null; } }, [ask]);
  useEffect(() => { if (!note) return; const t = setTimeout(() => F.set((s) => (s.note?.n === note.n ? { note: null } : {})), note.undo ? 6000 : 4500); return () => clearTimeout(t); }, [note, F]);
  useLayoutEffect(() => { // beside the hand, inside the window
    const e = box.current; if (!e || phone) return;
    const k = cardScale(), w = e.offsetWidth * k, h = e.offsetHeight * k;
    e.style.transformOrigin = "0 0"; e.style.transform = k > 1 ? `scale(${k})` : "none"; e.style.left = `${Math.max(10, Math.min(innerWidth - w - 10, lastAt.x - w / 3))}px`; e.style.top = `${Math.max(48, Math.min(innerHeight - h - 60, lastAt.y + 22))}px`;
  }, [ask, phone]);
  return (
    <>
      {ask && <div ref={box} className="fe-ask mz-ink fe-pop" role="alertdialog" aria-label={ask.yes}>
        <p>{ask.words}</p><div><button ref={yes} type="button" className={MAIN} onClick={ask.run}>{ask.yes}</button>{ask.also && <button type="button" className={BTN} onClick={ask.also.run}>{ask.also.label}</button>}<button type="button" className={BTN} onClick={no}>Not now</button></div>
      </div>}
      {note && !ask && <div className="fe-note mz-ink" role="status">{note.text}{note.undo && <button type="button" onClick={F.undo}>Undo</button>}</div>}
    </>
  );
}

/** The board's own Add panel, with steps in it, at the spot that was picked; along the bottom of a phone. */
export function Adder({ phone }: { phone?: boolean }) {
  const F = useF(), a = useFlow((s) => s.adding), groups = useMemo(() => (a ? adds(!!F.board) : []), [!!a, F]); // eslint-disable-line react-hooks/exhaustive-deps -- as it opens
  const shut = () => F.set({ adding: null, link: null, drop: null });
  const from = useRef<HTMLElement | null>(null); // where the keys were: the panel takes them as it opens, before an effect here runs
  if (!a) from.current = null; else from.current ??= document.activeElement as HTMLElement;
  const back = () => { const el = from.current; shut(); requestAnimationFrame(() => el?.isConnected && el.focus({ preventScroll: true })); };
  useDismissOnEscape(!!a, back);
  useEffect(() => { if (!a) return; const out = (e: PointerEvent) => { if (!(e.target as Element).closest?.("[data-board-add]")) shut(); }; addEventListener("pointerdown", out, true); return () => removeEventListener("pointerdown", out, true); }, [!!a]); // eslint-disable-line react-hooks/exhaustive-deps
  if (!a) return null;
  const panel = (style: React.CSSProperties) => <AddPanel groups={groups} mode={phone ? "sheet" : "pop"} onClose={back} style={style} onPick={(c, row) => {
    if (c.key === "chat" && row) return F.hand(fromOf(F), { id: row.id, title: row.label });
    F.addStep(stepFrom(F.get().flow, c, row), a.spot, a.at);
  }} />;
  if (phone) return panel({ height: "60%", zIndex: 45 });
  const k = cardScale(), w = Math.min(520 * k, innerWidth - 16), h = Math.min(540 * k, innerHeight - 24);
  return <div className="fe-adder" style={{ width: w, left: Math.max(8, Math.min(innerWidth - w - 8, a.x + 14)), top: Math.max(12, Math.min(innerHeight - h - 8, a.y - 40)) }}>{panel({ position: "relative", left: 0, right: 0, maxHeight: h })}</div>;
}
/** The step whose answer the picked spot carries. */
function fromOf(F: FlowApi): string {
  const { adding, flow } = F.get(), s = adding?.spot;
  return !s || "at" in s ? "" : "line" in s ? flow.lines.find((l) => l.id === s.line)?.from ?? "" : s.from;
}
