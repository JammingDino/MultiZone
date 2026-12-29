// An automation on a board ("Wires"): small steps you place yourself, joined by lines, in its frame. Drawn in the board's own
// units and scaled as one, by the board's camera; its words keep their size on screen further out, as the Grid's cards do.
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { createPortal } from "react-dom";
import { Plus } from "lucide-react";
import type { Trigger } from "@/lib/types";
import { useApp } from "@/store/app";
import { useInFront } from "@/lib/paneChat";
import { usePoll } from "@/lib/usePoll";
import { flowRows, type FlowHost } from "../chatCards";
import { Adder, Asks, FlowBar, Gone } from "./bar";
import { LinkLayer, flowKeys, follow, keyInside, nodeEl, pressPort, openAdd, spotAt, stepKeys, useOpenFocus } from "./link";
import { isFar } from "@/lib/gridCards";
import { HEAD, NODE, into, landing, nameOf, needs, outOf, outY, places, portsOf, spotAfter, spotKey, spotOf, stepOf, type Port, type Step, TOKEN } from "./model";
import { Acts, Badges, Chip, Pills, StepEditor, asking, iconOf, plain, sayStep, toneOf, useStepDid, useZoneColour } from "./parts";
import { eventLine } from "./run";
import { FlowCtx, didsOf, makeFlow, useF, useFlow, useRun, type FlowApi, type FlowBoard } from "./store";
import "./flow.css";

interface Box { x: number; y: number; w: number; h: number }
/** How wide an open step is. */
const OPEN_W = 424;
/** The height of a step that only says something. */
const LOW = 104;

const path = ([x1, y1]: [number, number], [x2, y2]: [number, number]) => {
  if (Math.abs(y1 - y2) < 1 && x2 > x1) return `M${x1} ${y1}H${x2 - 3}`;
  const k = Math.max(34, Math.abs(x2 - x1) / 2); return `M${x1} ${y1}C${x1 + k} ${y1} ${x2 - k} ${y2} ${x2 - 3} ${y2}`;
};

/** What set the shown run off, in a line. */
function CameIn() { const f = useFlow((s) => s.flow), r = useRun(), w = r && eventLine(f, r); return w ? <p className="fe-hint">{w}</p> : null; }

interface NodeProps { s: Step; b: Box; open: boolean; sel: boolean; first: boolean; land: string; held: boolean; press: (e: React.PointerEvent, id: string) => void; reveal: (id: string) => void; wired: string; drop: string }
const Node = memo(function Node({ s, b, open, sel, first, land, held, press, reveal, wired, drop }: NodeProps) {
  const F = useF(), f = useFlow((x) => x.flow), d = useStepDid(s.id), I = iconOf(f, s), name = nameOf(f, s), tone = open ? (d && d.state !== "done" ? toneOf(d) : "done") : toneOf(d), colour = useZoneColour(s);
  const asks = d?.state === "waiting", acts = d?.state === "failed" || asks;
  return (
    <div className="fe-node" data-node={s.id} data-kind={s.kind} data-open={open || undefined} data-sel={sel || undefined} data-land={land || undefined} data-held={held || undefined} style={{ transform: `translate(${b.x}px,${b.y}px)`, width: b.w, height: open ? undefined : b.h }}
      role="group" aria-label={`${name}${d ? `: ${d.word}` : ""}`} tabIndex={sel || first ? 0 : -1} onFocus={() => { if (F.get().sel !== s.id) F.set({ sel: s.id }); }} onKeyDown={(e) => stepKeys(F, e, s.id, reveal)} onPointerDown={(e) => press(e, s.id)}
      onContextMenu={(e) => { if (!(e.target as Element).closest("input, textarea, [contenteditable]")) e.preventDefault(); }}>
      <div className="mz-gc fe-card fe-tile" data-lv="2" data-tone={tone} data-state={d?.state === "working" ? "working" : "x"}>
        <div className="mz-gc-head fe-head" data-grip>
          <span className="fe-ico" style={{ color: colour }}><I size={16} strokeWidth={1.9} /></span>
          {open && s.kind !== "on" ? <input className="fe-name" type="text" aria-label="Name" placeholder={name} value={s.name} onChange={(e) => F.setStep(s.id, { name: e.target.value }, "name")} /> : <span className="mz-gc-title">{name}</span>}
          {(open || !acts) && <Chip d={d} />}{/* one that asks says so with its buttons and its colour */}
        </div>
        {open ? <div className="fe-body"><StepEditor s={s} /></div> : <>
          <div className="fe-what"><p>{d?.error ? <span className="fe-err">{d.error}</span> : d?.asks ? d.asks : d?.out && s.kind === "run" ? plain(d.out) : s.kind === "run" ? <Pills text={s.prompt || "Nothing to do yet"} at={s.id} /> : (s.kind === "ask" && d?.asked) || sayStep(f, s)}</p>{s.kind === "on" && d && <CameIn />}</div>
          {acts ? <Acts id={s.id} d={d} /> : <Badges s={s} />}
        </>}
        <i className="fe-run" aria-hidden><i /></i>
      </div>
      {portsOf(s).map((p) => {
        const used = wired.includes(`|${p}|`), split = s.kind === "split", key = spotKey(spotAfter(f, s.id, p));
        return <button key={p} type="button" tabIndex={-1} className="fe-port" data-port={`${s.id} ${p}`} data-p={p || undefined} data-used={used || undefined} data-over={drop === key || undefined} {...(used ? {} : { "data-spot": key })}
          style={{ right: 0, top: outY(p) }}
          aria-label={`${split ? `${p === "yes" ? "Yes" : "No"}, ` : ""}from ${name}: press to add a step, drag to connect`} title="Press to add a step, drag to connect" onPointerDown={(e) => pressPort(F, e, s.id, p)}><i>{!used && <Plus size={13} strokeWidth={2.4} />}</i>{split && <span>{p === "yes" ? "Yes" : "No"}</span>}</button>;
      })}
    </div>
  );
});

function Canvas({ host }: { host: FlowHost }) {
  const F = useF(), f = useFlow((s) => s.flow), open = useFlow((s) => s.open), sel = useFlow((s) => s.sel), link = useFlow((s) => s.link), drop = useFlow((s) => s.drop), run = useRun();
  const z = useSyncExternalStore(host.zoom.sub, () => host.zoom.z), root = useRef<HTMLDivElement>(null), [openH, setOpenH] = useState(0), [drag, setDrag] = useState<{ id: string; dx: number; dy: number } | null>(null);
  const pos = useMemo(() => places(f), [f]), it = useRef(host.it); it.current = host.it;
  /** Where each step shows now: the open one is bigger, and those after or under it make room. */
  const boxes = useMemo(() => {
    const out: Record<string, Box> = {}, o = open ? pos[open] : undefined, dw = OPEN_W - NODE.w, dh = Math.max(NODE.h, openH) - NODE.h;
    for (const s of f.steps) {
      const [x0, y0] = pos[s.id]!; let x = x0, y = y0, w: number = NODE.w, h = s.kind === "run" ? NODE.h : LOW;
      if (o && s.id === open) { w = OPEN_W; h = NODE.h + dh; }
      else if (o && x0 < o[0] + NODE.w && x0 + NODE.w > o[0] && y0 > o[1]) y += dh;
      else if (o && x0 >= o[0] + NODE.w) x += dw;
      if (drag?.id === s.id) { x += drag.dx; y += drag.dy; }
      out[s.id] = { x, y, w, h };
    }
    return out;
  }, [f, pos, open, openH, drag]);
  const boxRef = useRef(boxes); boxRef.current = boxes; const live = useRef(pos); live.current = pos;

  useLayoutEffect(() => { F.root = root.current; }, [F]);
  useLayoutEffect(() => {
    const c = open ? nodeEl(F, open)?.firstElementChild as HTMLElement | null : null; if (!c) { setOpenH(0); return; }
    const ob = new ResizeObserver(() => setOpenH(c.offsetHeight)); ob.observe(c); return () => ob.disconnect();
  }, [open, F]);
  // The frame is as big as its steps need, and the arrows that start from one follow it.
  useEffect(() => { F.fit(f.at, needs(pos), pos); }, [f.at, pos, F, host.it.w, host.it.h]);

  // Whatever is opened or reached by keys is brought into view, and to a size to read when it is opened.
  const reveal = useCallback((id: string) => { const b = boxRef.current[id]; if (b) F.board!.look({ x: it.current.x + b.x, y: it.current.y + b.y, w: b.w, h: b.h }, F.get().open === id); }, [F]);
  useEffect(() => { if (open && openH) reveal(open); }, [open, openH > 0]); // eslint-disable-line react-hooks/exhaustive-deps -- as it opens, not as it grows
  useOpenFocus(open);
  useEffect(() => { // over whatever lies beside the frame, and nothing of the board is styled meanwhile
    if (!open) return;
    const over = [host.body.parentElement!, host.body.closest("[data-board-tab]")!]; over.forEach((e) => e.setAttribute("data-over", "")); return () => over.forEach((e) => e.removeAttribute("data-over"));
  }, [open, host.body]);

  // The frame's edge goes round an open step, and round one in the hand; its size on the board stays that of its steps.
  useLayoutEffect(() => {
    if (!open && !drag) return;
    const el = host.body.parentElement!, e = el.style, all = Object.values(boxes);
    el.dataset.grown = ""; e.minWidth = `${(Math.max(...all.map((b) => b.x + b.w)) + 24) * z}px`; e.minHeight = `${(Math.max(...all.map((b) => b.y + b.h)) + 24) * z}px`;
    return () => { delete el.dataset.grown; e.minWidth = e.minHeight = ""; };
  }, [open, drag, boxes, z, host.body]);

  // After a zoom the steps are laid out for the new size two a frame, as the Grid's cards are; from far out, where only a summary stood, all at once.
  const wasFar = useRef(false);
  useLayoutEffect(() => {
    if (isFar(NODE.w, z)) { wasFar.current = true; return; }
    const every = wasFar.current; wasFar.current = false;
    const l = root.current!, lv = z < 0.8 ? "1" : "2", big = String(Math.max(1, 1 / z));
    const todo = [...l.querySelectorAll<HTMLElement>("[data-node]")].filter((e) => e.dataset.lv !== lv || e.style.getPropertyValue("--big") !== big); let raf = 0;
    const next = () => { for (const e of todo.splice(every ? 0 : -2)) { e.dataset.lv = lv; e.style.setProperty("--big", big); } if (todo.length) raf = requestAnimationFrame(next); else l.dataset.lv = lv; };
    next(); return () => cancelAnimationFrame(raf);
  }, [z, f.steps.length]);

  // The light along a working step: eight times a second by hand, never at the screen's rate.
  const dids = run && didsOf(run), busy = useApp((a) => !!dids && f.steps.some((s) => { const d = dids[s.id]; return d?.state === "working" && !(d.chat && asking(a, d.chat)); })); // not while it waits for you
  const lit = useRef(0);
  const inFront = useInFront(busy); // behind another tab nobody sees it
  usePoll(() => { lit.current = (lit.current + 1) % 12; for (const e of root.current!.querySelectorAll<HTMLElement>('[data-state="working"] > .fe-run > i')) e.style.transform = `translateX(${-100 + (lit.current * 400) / 12}%)`; }, 125, busy && inFront && !matchMedia("(prefers-reduced-motion: reduce)").matches);

  useEffect(() => { // over a step the wheel is still the board's, unless something in it has its own to scroll
    const l = root.current!, wheel = (e: WheelEvent) => {
      if (!e.ctrlKey && !e.metaKey) for (let el = e.target as HTMLElement | null; el && el !== l; el = el.parentElement) if (el.scrollHeight > el.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(el).overflowY)) return;
      e.preventDefault(); F.board!.pass(e);
    };
    const p = l.parentElement!; p.addEventListener("wheel", wheel, { passive: false }); return () => p.removeEventListener("wheel", wheel);
  }, [F]);

  /** A press on a step: a tap opens it, a drag places it. What is the board's (its pen, a finger that moves it) goes there. */
  const press = useCallback((e: React.PointerEvent, id: string) => {
    const t = e.target as Element, isOpen = F.get().open === id, grip = !!t.closest("[data-grip]");
    if (t.closest("button, input, select, textarea, summary, a, [contenteditable]")) { e.stopPropagation(); return; }
    if (!isOpen && F.board!.takes(e.nativeEvent, grip)) { e.preventDefault(); F.board!.pass(e.nativeEvent); return; }
    if (e.button !== 0) return;
    if (isOpen && !grip) { e.stopPropagation(); return; } // words in it can be picked
    e.stopPropagation(); if (F.get().sel !== id) F.set({ sel: id });
    const x0 = e.clientX, y0 = e.clientY, k = root.current!.getBoundingClientRect().width / root.current!.offsetWidth; let on = false, last = { dx: 0, dy: 0 }, tick = 0;
    (e.target as Element).releasePointerCapture?.(e.pointerId);
    follow(e.pointerId, (m) => {
      if (!on && Math.hypot(m.clientX - x0, m.clientY - y0) < 5) return;
      on = true; last = { dx: (m.clientX - x0) / k, dy: (m.clientY - y0) / k };
      if (!tick) tick = requestAnimationFrame(() => { tick = 0; setDrag({ id, ...last }); });
      if (id !== "on" && !into(F.get().flow, id).length) { const s = spotAt(F, m.clientX, m.clientY); if (F.get().drop !== s) F.set({ drop: s }); }
    }, (m) => {
      cancelAnimationFrame(tick); setDrag(null);
      const to = spotOf(F.get().drop); F.set({ drop: null });
      if (m.type === "pointercancel") return;
      if (!on) { if (!isOpen) F.set({ open: id, adding: null }); return; }
      if (to) return F.moveStep(id, to);
      const at = Object.fromEntries(Object.entries(live.current).map(([q, v]) => [q, q === id ? [Math.max(16, Math.round((v[0] + last.dx) / 8) * 8), Math.max(HEAD + 8, Math.round((v[1] + last.dy) / 8) * 8)] : v])) as Record<string, [number, number]>;
      F.change((x) => ({ ...x, at }));
    });
  }, [F]);

  // ── Where the lines go ──
  const portAt = (id: string, p: Port): [number, number] => { const b = boxes[id]!; return [b.x + b.w, b.y + outY(p)]; };
  const inAt = (id: string): [number, number] => { const b = boxes[id]!; return [b.x, b.y + NODE.py]; };
  const lines = f.lines.map((l) => { const a = portAt(l.from, l.port), b = inAt(l.to); return { l, a, b, d: path(a, b), k: lineTone(dids, l), key: `line ${l.id}` }; });
  const at = open ?? sel, reads = at ? [...new Set([...(stepOf(f, at)?.prompt ?? "").matchAll(TOKEN)].filter((m) => m[1]![0] === "@").map((m) => m[1]!.slice(1)))].filter((r) => boxes[r] && !into(f, at).some((l) => l.from === r)) : [];

  return (
    <div ref={root} className="fe-layer" data-linking={link ? "" : undefined} style={{ width: host.it.w, height: host.it.h }}>
      <svg className="fe-lines" width={host.it.w} height={host.it.h} aria-hidden>
        {lines.map(({ l, d, b, k, key }) => <g key={l.id} data-k={k} data-over={drop === key || undefined}><path className="fe-hit" data-spot={key} d={d} /><path className="fe-l" d={d} /><path className="fe-l fe-tip" d={`M${b[0] - 9} ${b[1] - 5}L${b[0] - 3} ${b[1]}L${b[0] - 9} ${b[1] + 5}`} /></g>)}
        {reads.map((r) => { const a = boxes[r]!, b = boxes[at!]!; return <path key={r} className="fe-reads" d={`M${a.x + a.w / 2} ${a.y + a.h}C${a.x + a.w / 2} ${a.y + a.h + 70} ${b.x - 40} ${b.y + 170} ${b.x} ${b.y + 88}`} />; })}
      </svg>
      {lines.map(({ l, a, b, key }) => <button key={l.id} type="button" tabIndex={-1} className="fe-plus" data-spot={key} data-over={drop === key || undefined} aria-label={`Add a step between ${nameOf(f, stepOf(f, l.from))} and ${nameOf(f, stepOf(f, l.to))}`} title="Add a step here" style={{ transform: `translate(${(a[0] + b[0]) / 2}px,${(a[1] + b[1]) / 2}px)` }} onPointerDown={(e) => e.stopPropagation()} onClick={(e) => openAdd(F, { line: l.id }, e.clientX || 200, e.clientY || 200)}><i><Plus size={12} strokeWidth={2.4} /></i></button>)}
      {f.steps.map((s, i) => { const v = link && link.from !== s.id ? landing(f, link.from, link.port, s.id) : null; return <Node key={s.id} s={s} b={boxes[s.id]!} open={open === s.id} sel={sel === s.id} first={!sel && i === 0} press={press} reveal={reveal} held={drag?.id === s.id} drop={drop ?? ""} wired={outOf(f, s.id).map((l) => `|${l.port}|`).join("")} land={v ? (v.ok ? (link!.to === s.id ? "here" : "yes") : "no") : link ? "from" : ""} />; })}
    </div>
  );
}
/** How a line shows in the run that is shown. */
export function lineTone(dids: ReturnType<typeof didsOf> | undefined, l: { from: string; port: Port; to: string }): string {
  const a = dids?.[l.from], b = dids?.[l.to];
  if (!a) return "idle";
  if (a.state === "off" || (l.port && a.yes !== undefined && a.yes !== (l.port === "yes"))) return "off";
  return !b ? "idle" : b.state === "working" ? "lit" : b.state === "failed" || b.state === "waiting" ? "ask" : b.state === "off" ? "off" : "done";
}

/** The flow of an automation frame, put into it by the board (BoardTab.tsx). */
export function BoardFlow({ host, board, openChat, renewed, made }: { host: FlowHost; board: (key: string) => FlowBoard; openChat: (chat: string) => void; renewed: (from: string, to: Trigger) => void; made: (key: string, F: FlowApi | null) => void }) {
  const [F] = useState(() => makeFlow(host.it.trigger, board(host.key), openChat, renewed)), t = useFlowOf(F), z = useSyncExternalStore(host.zoom.sub, () => host.zoom.z);
  useEffect(() => { made(host.key, F); const off = F.live(); return () => { made(host.key, null); off(); }; }, []); // eslint-disable-line react-hooks/exhaustive-deps -- once for its frame
  useEffect(() => F.placed(host.it.np ?? {}), [host.it.np, F]);
  const over = useFlowOn(F); // the board is asked for a step, a line or an answer
  const rows = flowRows(HEAD * z);
  if (!t) return <FlowCtx.Provider value={F}>{!!rows && <div className="fe" data-flow={host.it.trigger}><Gone /></div>}{over && createPortal(<div className="fe fe-over"><Asks /></div>, document.body)}</FlowCtx.Provider>;
  return (
    <FlowCtx.Provider value={F}>
      <div className="fe" data-flow={host.it.trigger} onKeyDown={(e) => { flowKeys(F, e); if (e.key === "Escape" && !e.defaultPrevented && keyInside(e)) { e.preventDefault(); e.stopPropagation(); F.board!.leave(); } }}>
        <Canvas host={host} />
        {!!rows && <FlowBar rows={rows as 1 | 2} tidy={() => F.change((x) => ({ ...x, at: {} }))} />}
        {over && createPortal(<div className="fe fe-over"><LinkLayer /><Adder /><Asks /></div>, document.body)}
      </div>
    </FlowCtx.Provider>
  );
}
const useFlowOf = (F: FlowApi) => useSyncExternalStore(F.store.subscribe, () => F.get().t && F.get().flow.steps.length ? F.get().t : null);
const useFlowOn = (F: FlowApi) => useSyncExternalStore(F.store.subscribe, () => { const s = F.get(); return !!(s.link || s.adding || s.ask || s.note); });
