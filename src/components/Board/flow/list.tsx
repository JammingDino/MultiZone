// An automation on a phone ("Steps"): the flow down the page, a step a row, its lines at the left and what came of it under it.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { GripVertical, Plus } from "lucide-react";
import { phoneStandalone } from "@/lib/remote/phone";
import type { Trigger } from "@/lib/types";
import { readAutos } from "../chatCards";
import { Sheet } from "../PhoneSheets";
import { Adder, Asks, FlowBar, Gone, RunOnce } from "./bar";
import { lineTone } from "./canvas";
import { LinkLayer, flowKeys, follow, nodeEl, openAdd, pressPort, spotAt, stepKeys, useOpenFocus } from "./link";
import { checkWords, endSpot, into, landing, nameOf, order, outOf, portsOf, spotAfter, spotKey, spotOf, stepOf, type Flow, type Step } from "./model";
import { Badges, Chip, Pills, Result, StepEditor, iconOf, sayStep, toneOf, useStepDid } from "./parts";
import { FlowCtx, didsOf, makeFlow, useF, useFlow, useRun } from "./store";
import "./flow.css";

const LANE = 26, X0 = 22;
/** Which lane each step's dot is on: the first way out keeps its lane, others take the next free one, and paths that meet take the leftmost. */
export function lanes(f: Flow, all: Step[]): Map<string, number> {
  const at = new Map<string, number>(), row = new Map(all.map((s, i) => [s.id, i]));
  for (const s of all) {
    const ins = into(f, s.id).filter((l) => at.has(l.from));
    if (!ins.length) { at.set(s.id, 0); continue; }
    if (ins.length > 1) { at.set(s.id, Math.min(...ins.map((l) => at.get(l.from)!))); continue; }
    const l = ins[0]!, sib = portsOf(stepOf(f, l.from)!).flatMap((p) => outOf(f, l.from, p)), me = at.get(l.from)!;
    const taken = new Set(f.lines.filter((x) => at.has(x.from) && row.get(x.from)! < row.get(s.id)! && row.get(x.to)! > row.get(s.id)!).map((x) => at.get(x.to) ?? at.get(x.from)!)); // a line passes this row there
    let lane = me + sib.findIndex((x) => x.id === l.id); while (taken.has(lane) && lane !== me) lane++;
    at.set(s.id, lane);
  }
  return at;
}

function Row({ s, x, last, held, press, reveal }: { s: Step; x: number; last: boolean; held: number | null; press: (e: React.PointerEvent, s: Step) => void; reveal: (id: string) => void }) {
  const F = useF(), f = useFlow((q) => q.flow), open = useFlow((q) => q.open === s.id), sel = useFlow((q) => q.sel === s.id || (!q.sel && s.kind === "on")), link = useFlow((q) => q.link), drop = useFlow((q) => q.drop), d = useStepDid(s.id);
  const I = iconOf(f, s), name = nameOf(f, s), ins = into(f, s.id), via = ins.map((l) => l.port).find(Boolean), loose = s.kind !== "on" && !ins.length, v = link && link.from !== s.id ? landing(f, link.from, link.port, s.id) : null;
  return (
    <div className="fe-line" data-loose={loose || undefined}>
      <span className="fe-dot" data-tone={toneOf(d)} style={{ left: x }} aria-hidden><I size={13} strokeWidth={2} /></span>
      <div className="fe-row-card" data-node={s.id} data-open={open || undefined} data-sel={sel || undefined} data-tone={open && (!d || d.state === "done") ? "done" : toneOf(d)} data-held={held !== null || undefined} data-land={v ? (v.ok ? (link!.to === s.id ? "here" : "yes") : "no") : undefined} style={held !== null ? { transform: `translateY(${held}px)` } : undefined}
        role="group" aria-label={`${name}${d ? `: ${d.word}` : ""}`} tabIndex={sel ? 0 : -1} onFocus={() => { if (F.get().sel !== s.id) F.set({ sel: s.id }); }} onKeyDown={(e) => stepKeys(F, e, s.id, reveal)} onPointerDown={(e) => press(e, s)}>
        {via && <span className="fe-via">If {via}</span>}
        <div className="fe-rhead">{open && s.kind !== "on" ? <input className="fe-name" type="text" aria-label="Name" placeholder={name} value={s.name} onChange={(e) => F.setStep(s.id, { name: e.target.value }, "name")} /> : <b>{name}</b>}<Chip d={d} />{s.kind === "run" && !open && <span className="fe-mv" data-move title="Drag to another place" aria-hidden><GripVertical size={15} /></span>}</div>
        {open ? <div className="fe-body"><StepEditor s={s} /></div> : <>
          {s.check && s.kind !== "split" && <p className="fe-cond"><b>Only if</b> {checkWords(f, s)}</p>}
          {!(s.kind === "ask" && d?.asks) && <p className="fe-text">{s.kind === "run" ? <Pills text={s.prompt || "Nothing to do yet"} at={s.id} /> : (s.kind === "ask" && d?.asked) || sayStep(f, s)}</p>}
          {loose && <p className="fe-cond">Nothing leads here yet: open it to see how</p>}
          <Badges s={{ ...s, check: null }} />
          {s.kind !== "on" && <Result id={s.id} bare />}
        </>}
      </div>
      {!last || portsOf(s).length ? <div className="fe-between" style={{ paddingLeft: Math.max(0, x - X0) }}>{portsOf(s).map((p) => { const k = spotKey(spotAfter(f, s.id, p)); return (
        <button key={p} type="button" tabIndex={-1} data-port={`${s.id} ${p}`} data-spot={k} data-over={drop === k || undefined} data-used={outOf(f, s.id, p).length ? "" : undefined} className="fe-gap" aria-label={`${p ? `If ${p}: ` : ""}add a step after ${name}, or drag to connect`} onPointerDown={(e) => pressPort(F, e, s.id, p)}><i><Plus size={13} strokeWidth={2.4} /></i>{p && <span>If {p}</span>}<em>{drop === k ? "Goes here" : ""}</em></button>); })}</div> : null}
    </div>
  );
}

function Steps() {
  const F = useF(), f = useFlow((s) => s.flow), open = useFlow((s) => s.open), link = useFlow((s) => s.link), drop = useFlow((s) => s.drop), run = useRun(), dids = run && didsOf(run);
  const all = order(f), lane = lanes(f, all), wide = Math.max(0, ...lane.values()), list = useRef<HTMLDivElement>(null), [ys, setYs] = useState<Record<string, number>>({}), [held, setHeld] = useState<{ id: string; dy: number } | null>(null);
  const x = (id: string) => X0 + (lane.get(id) ?? 0) * LANE, gutter = X0 + wide * LANE + 24, reveal = (id: string) => nodeEl(F, id)?.scrollIntoView({ block: "nearest" });
  useLayoutEffect(() => { F.root = list.current; }, [F]);
  useOpenFocus(open);
  useEffect(() => { // a step that opens low down comes up to where all of it can be seen
    const n = open && nodeEl(F, open), v = list.current!.parentElement!, a = v.getBoundingClientRect(), r = n && n.getBoundingClientRect(); if (r && (r.bottom > a.bottom || r.top < a.top)) v.scrollTop += r.top - a.top - Math.max(12, Math.min(60, a.height - r.height - 12));
  }, [open, F]);
  useLayoutEffect(() => { // the lines go from dot to dot, wherever the rows are
    const l = list.current!, read = () => setYs((was) => { const now = Object.fromEntries([...l.querySelectorAll<HTMLElement>("[data-node]")].map((e) => [e.dataset.node!, (e.parentElement as HTMLElement).offsetTop + 26])); return JSON.stringify(now) === JSON.stringify(was) ? was : now; });
    read(); const ob = new ResizeObserver(read); ob.observe(l); for (const c of l.children) ob.observe(c); return () => ob.disconnect();
  }, [f, open, run]);

  const press = (e: React.PointerEvent, s: Step) => {
    const t = e.target as Element;
    if (t.closest("button, input, select, textarea, summary, a, [contenteditable]") || e.button !== 0) return;
    const grip = !!t.closest("[data-move]"), x0 = e.clientX, y0 = e.clientY, can = s.kind === "run" && (grip || e.pointerType === "mouse") && F.get().open !== s.id; let on = false;
    if (grip) { e.preventDefault(); (e.target as Element).releasePointerCapture?.(e.pointerId); }
    follow(e.pointerId, (m) => {
      if (!on && Math.hypot(m.clientX - x0, m.clientY - y0) < 6) return;
      on = true; if (!can) return;
      setHeld({ id: s.id, dy: m.clientY - y0 }); const k = spotAt(F, m.clientX, m.clientY); if (F.get().drop !== k) F.set({ drop: k });
    }, (m) => {
      setHeld(null); const to = spotOf(F.get().drop); F.set({ drop: null });
      if (m.type === "pointercancel") return;
      if (!on) { if (F.get().open !== s.id && !getSelection()?.toString()) F.set({ open: s.id, sel: s.id, adding: null }); } else if (can && to) F.moveStep(s.id, to);
    });
  };
  return (
    <div className="fe-page" data-linking={link ? "" : undefined} onPointerDown={(e) => { if (!(e.target as Element).closest("[data-node], button")) F.set({ open: null, adding: null, link: null }); }}>
      <div ref={list} className="fe-list" style={{ "--gut": `${gutter}px` } as React.CSSProperties}>
        <svg className="fe-lines fe-gut" aria-hidden style={{ width: gutter }}>
          {f.lines.map((l) => { const x1 = x(l.from), y1 = ys[l.from], x2 = x(l.to), y2 = ys[l.to]; if (y1 === undefined || y2 === undefined) return null;
            const d = x1 === x2 ? `M${x1} ${y1}V${y2}` : x2 > x1 ? `M${x1} ${y1}V${y1 + 30}C${x1} ${y1 + 52} ${x2} ${y1 + 36} ${x2} ${y1 + 62}V${y2}` : `M${x1} ${y1}V${y2 - 62}C${x1} ${y2 - 34} ${x2} ${y2 - 52} ${x2} ${y2 - 26}V${y2}`;
            return <g key={l.id} data-k={lineTone(dids, l)} data-over={drop === `line ${l.id}` || undefined}><path className="fe-l" d={d} /></g>; })}
        </svg>
        {all.map((s, i) => <Row key={s.id} s={s} x={x(s.id)} last={i === all.length - 1} held={held?.id === s.id ? held.dy : null} press={press} reveal={reveal} />)}
      </div>
    </div>
  );
}

export function FlowSheet({ id, onOpen, renewed, onClose }: { id: string; onOpen: (chat: string) => void; renewed: (from: string, to: Trigger) => void; onClose: () => void }) {
  const away = phoneStandalone(), [F] = useState(() => makeFlow(id, null, onOpen, renewed));
  useEffect(() => { if (!away) readAutos([id]); return F.live(); }, []); // eslint-disable-line react-hooks/exhaustive-deps -- once
  return <FlowCtx.Provider value={F}><Body away={away} onClose={onClose} /></FlowCtx.Provider>;
}
function Body({ away, onClose }: { away: boolean; onClose: () => void }) {
  const F = useF(), t = useFlow((s) => s.t), gone = useFlow((s) => s.gone), sel = useFlow((s) => s.open ?? s.sel), f = useFlow((s) => s.flow), open = useFlow((s) => !!s.open);
  const sub = away ? "On your computer" : t ? undefined : gone ? "This automation was deleted" : "Reading the automation";
  return (<>
    <Sheet title="Automation" sub={sub} onClose={onClose}>
      {t && !away && <div className="fe fe-phone" data-phone onKeyDown={(e) => flowKeys(F, e)}>
        <FlowBar rows={2} phone />
        <Steps />
        {!open && <div className="fe-phonebar"><button type="button" className="fe-btn" onClick={() => openAdd(F, endSpot(f, sel), innerWidth / 2, innerHeight / 2)}><Plus size={18} strokeWidth={2} />Add</button><RunOnce /></div>}
      </div>}
      {gone && <div className="fe fe-phone" data-phone><Gone /></div>}
    </Sheet>
    {createPortal(<div className="fe fe-over" data-phone><LinkLayer /><Adder phone /><Asks phone /></div>, document.body)}
  </>);
}
