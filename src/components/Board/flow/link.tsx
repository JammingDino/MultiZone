// Drawing a line from a step's output, by mouse, pen, finger or keys; and the keys the board's flow and the phone's list share.
import { useEffect, useRef } from "react";
import { Ban, Link2 } from "lucide-react";
import { cardScale } from "@/store/app";
import { into, landing, nameOf, order, outOf, portsOf, spotAfter, spotOf, stepOf, type Port, type Spot } from "./model";
import { useF, useFlow, type FlowApi } from "./store";

const portEl = (F: FlowApi, id: string, port: Port) => F.root?.querySelector<HTMLElement>(`[data-port="${id} ${port}"]`);
export const nodeEl = (F: FlowApi, id: string) => F.root?.querySelector<HTMLElement>(`[data-node="${id}"]`);
/** What is under screen point (x, y) in this flow: the element with `attr` nearest it. */
const under = (F: FlowApi, x: number, y: number, attr: string) => { const e = document.elementFromPoint(x, y)?.closest<HTMLElement>(`[${attr}]`); return e && F.root?.contains(e) ? e.getAttribute(attr) : null; };
export const spotAt = (F: FlowApi, x: number, y: number) => under(F, x, y, "data-spot");

let openedAt = -1e4; // a finger's click comes after the step has opened under it: it must not land in a field there
/** Where the hand last was, so what is asked is asked there. */
export const lastAt = { x: 0, y: 0, type: "mouse" };
if (typeof window !== "undefined") {
  for (const type of ["mousedown", "click"]) addEventListener(type, (e) => { if (lastAt.type === "touch" && performance.now() - openedAt < 400 && (e.target as Element).closest?.(".fe")) { e.preventDefault(); e.stopPropagation(); } }, true);
  addEventListener("pointerup", (e) => { lastAt.x = e.clientX; lastAt.y = e.clientY; lastAt.type = e.pointerType; }, true);
  addEventListener("keydown", (e) => { const r = (e.target as Element).closest?.(".fe") && document.activeElement?.closest(".fe [data-node], .fe button, .fe input")?.getBoundingClientRect(); if (r) { lastAt.x = r.left + r.width / 2; lastAt.y = r.top + 30; } lastAt.type = "keys"; }, true);
}
const mid = (e: Element) => { const r = e.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2] as const; };
/** Opens the list of steps to add at `spot`, by screen point (x, y); `at`: where on the frame it was let go. */
export const openAdd = (F: FlowApi, spot: Spot, x: number, y: number, at?: [number, number]) => F.set({ adding: { spot, x, y, at }, open: null });

const hand = { x: 0, y: 0 };
/** Listens to one pointer until it is let go. */
export function follow(id: number, move: (m: PointerEvent) => void, up: (m: PointerEvent) => void) {
  const mine = (f: (m: PointerEvent) => void) => (m: PointerEvent) => { if (m.pointerId === id) f(m); }, on = mine(move), end = mine((m) => { removeEventListener("pointermove", on); removeEventListener("pointerup", end); removeEventListener("pointercancel", end); up(m); });
  addEventListener("pointermove", on); addEventListener("pointerup", end); addEventListener("pointercancel", end);
}

/** A press on a step's output: drag it to draw a line, or press it to add a step there. */
export function pressPort(F: FlowApi, e: React.PointerEvent, from: string, port: Port) {
  if (e.button !== 0) return;
  e.stopPropagation(); e.preventDefault();
  const x0 = e.clientX, y0 = e.clientY, el = e.currentTarget as HTMLElement; let drawing = false, edge = 0;
  el.releasePointerCapture?.(e.pointerId); // a finger holds what it pressed: what is under it is asked for by place
  const hit = () => {
    const to = under(F, hand.x, hand.y, "data-node"), drop = to ? null : spotAt(F, hand.x, hand.y), chat = to || drop ? null : F.board?.chatAt(hand.x, hand.y) ?? null, s = F.get();
    if (s.link?.to !== to || s.drop !== drop || s.link?.chat?.id !== chat?.id) F.set({ link: { from, port, to, keys: false, chat }, drop }); draw(F);
  };
  follow(e.pointerId, (m) => {
    hand.x = m.clientX; hand.y = m.clientY;
    if (!drawing) {
      if (Math.hypot(hand.x - x0, hand.y - y0) < 5) return;
      drawing = true; F.set({ link: { from, port, to: null, keys: false }, adding: null, open: null, ask: null });
      const area = F.root!.closest<HTMLElement>("[data-board-tab]") ?? F.root!;
      if (F.board) edge = window.setInterval(() => { const b = area.getBoundingClientRect(), m2 = 40, dx = hand.x < b.left + m2 ? 70 : hand.x > b.right - m2 ? -70 : 0, dy = hand.y < b.top + m2 + 50 ? 70 : hand.y > b.bottom - m2 ? -70 : 0; if (dx || dy) { F.board!.pan(dx, dy); requestAnimationFrame(hit); } }, 130);
    }
    hit();
  }, (m) => {
    clearInterval(edge);
    const s = F.get(), f = s.flow;
    if (!drawing) { if (m.type === "pointerup") { const [x, y] = mid(el); openAdd(F, spotAfter(f, from, port), x, y); } return; }
    const to = s.link?.to, chat = s.link?.chat, spot = spotOf(s.drop);
    if (m.type === "pointercancel") F.set({ link: null, drop: null });
    else if (to) { F.set({ link: null, drop: null }); if (to !== from) F.join(from, port, to); }
    else if (chat) F.hand(from, chat);
    else if (spot && "line" in spot) { F.set({ link: null }); openAdd(F, spot, m.clientX, m.clientY); }
    else { const n = outOf(f, from, port).length; F.set({ drop: null }); openAdd(F, { from, port }, m.clientX, m.clientY, F.board ? toFrame(F, m.clientX, m.clientY) : undefined); if (n) F.say("A second line out: both will run at the same time"); }
  });
}
/** Screen point (x, y) on the frame, in the board's units: where a step let go there would start. */
export function toFrame(F: FlowApi, x: number, y: number): [number, number] {
  const b = F.root!.getBoundingClientRect(), z = b.width / (F.root!.offsetWidth || 1) || 1;
  return [Math.round((x - b.left) / z / 8) * 8, Math.round((y - b.top) / z / 8) * 8 - 56];
}

let wire: SVGPathElement | null = null, tag: HTMLElement | null = null;
/** The line in the hand, from the output to the pointer or the step it would go to. Written straight to the page. */
function draw(F: FlowApi) {
  const l = F.get().link; if (!l || !wire) return;
  const p = portEl(F, l.from, l.port), t = l.to && l.keys ? nodeEl(F, l.to) : null; if (!p) return;
  const [x1, y1] = mid(p), r = t?.getBoundingClientRect(), x2 = r ? r.left + Math.min(r.width / 2, 60) : hand.x, y2 = r ? r.top + 8 : hand.y, k = Math.max(24, Math.hypot(x2 - x1, y2 - y1) / 3);
  wire.setAttribute("d", !F.board ? `M${x1} ${y1}C${x1} ${y1 + k} ${x2} ${y2 > y1 ? y2 - k : y2} ${x2} ${y2}` : `M${x1} ${y1}C${x1 + k} ${y1} ${x2 > x1 ? x2 - k : x2} ${y2} ${x2} ${y2}`);
  if (tag) { const k = cardScale(), w = tag.offsetWidth * k; tag.style.transform = `translate(${Math.round(Math.max(8, Math.min(innerWidth - w - 8, x2 - w / 2)))}px,${Math.round(Math.max(8, y2 - 52 * k))}px)${k > 1 ? ` scale(${k})` : ""}`; }
}
export function LinkLayer() {
  const F = useF(), link = useFlow((s) => s.link), f = useFlow((s) => s.flow), drop = useFlow((s) => s.drop), adding = useFlow((s) => !!s.adding);
  useEffect(() => draw(F)); // after each change of what it is over
  if (!link) return null;
  const v = link.to ? landing(f, link.from, link.port, link.to) : null;
  const says = v ? v.says : link.chat ? `Hands the answer to "${link.chat.title}"` : drop ? "Adds a step in between" : link.keys ? "Arrows choose a step, Enter connects, Esc stops" : "Let go to add a step here";
  return (
    <div className="fe-link" data-no={v && !v.ok ? "" : undefined} data-rest={adding ? "" : undefined}>
      <svg aria-hidden><path ref={(e) => { wire = e; }} /></svg>
      {!adding && <div ref={(e) => { tag = e; }} role="status" className="fe-tag">{v && !v.ok ? <Ban size={13} /> : <Link2 size={13} />}{link.keys && link.to && <b>{nameOf(f, stepOf(f, link.to))}:</b>}{says}</div>}
    </div>
  );
}

/** Brings a step into view, picked and with the keys on it. */
export function goTo(F: FlowApi, id: string | undefined, reveal: (id: string) => void) {
  if (!id) return;
  F.set({ sel: id }); requestAnimationFrame(() => { nodeEl(F, id)?.focus({ preventScroll: true }); reveal(id); });
}
/** The keys on step `id`. */
export function stepKeys(F: FlowApi, e: React.KeyboardEvent, id: string, reveal: (id: string) => void) {
  const s = F.get(), f = s.flow, me = stepOf(f, id), go = (to: string | undefined) => goTo(F, to, reveal); if (!me) return;
  const stop = () => { e.preventDefault(); e.stopPropagation(); };
  if (e.key === "Escape" && !s.link) { if (s.open) { stop(); F.set({ open: null }); void F.save(); go(id); } return; }
  if (e.target !== e.currentTarget || e.ctrlKey || e.metaKey || e.altKey) return;
  if (e.repeat && !/^(Arrow|Tab)/.test(e.key)) return stop(); // a key held down is one press: Delete took out step after step
  const all = order(f), ports = portsOf(me), port = ports[e.shiftKey ? ports.length - 1 : 0]!;
  if (s.link?.keys) {
    const can = all.filter((x) => landing(f, s.link!.from, s.link!.port, x.id).ok), i = can.findIndex((x) => x.id === s.link!.to);
    if (e.key.startsWith("Arrow")) { stop(); const d = e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : -1, to = can[(i + d + can.length) % can.length]?.id ?? null; F.set({ link: { ...s.link, to } }); if (to) reveal(to); }
    else if (e.key === "Enter") { stop(); const { from, port: p, to } = s.link; F.set({ link: null }); if (to) F.join(from, p, to); }
    else if (e.key === "Escape") { stop(); F.set({ link: null }); }
    return;
  }
  const arrow = ({ ArrowRight: 1, ArrowDown: 2, ArrowLeft: -1, ArrowUp: -2 } as Record<string, number>)[e.key];
  if (arrow) {
    stop();
    if (e.shiftKey) { const l = arrow > 0 ? outOf(f, id)[0] : into(f, id)[0], a = l && (arrow > 0 ? outOf(f, l.to)[0]?.id ?? "" : into(f, l.from)[0]?.id); if (me.kind === "run" && l && a !== undefined) { if (a) F.moveStep(id, { line: a }); else F.moveStep(id, { from: l.to, port: "" }); go(id); } return; }
    const i = all.findIndex((x) => x.id === id);
    go(Math.abs(arrow) === 2 ? all[i + Math.sign(arrow)]?.id : arrow > 0 ? outOf(f, id)[0]?.to ?? all[i + 1]?.id : into(f, id)[0]?.from ?? all[i - 1]?.id);
  } else if (e.key === "Enter" || e.key === " ") { stop(); F.set({ open: id, sel: id }); }
  else if (/^n$/i.test(e.key)) { stop(); const [x, y] = mid(portEl(F, id, port) ?? nodeEl(F, id)!); openAdd(F, spotAfter(f, id, port), x, y); }
  else if (/^c$/i.test(e.key)) { stop(); if (!all.some((x) => landing(f, id, port, x.id).ok)) return F.say("There is no other step it can go to yet"); F.set({ link: { from: id, port, to: null, keys: true } }); const n = nodeEl(F, id)!.getBoundingClientRect(); hand.x = n.right + 60; hand.y = n.bottom + 40; }
  else if (e.key === "Delete" || e.key === "Backspace") { stop(); const prev = into(f, id)[0]?.from; F.takeOut(id); go(prev); }
}
/** Was the key pressed in here? A menu, the Add panel or a question drawn elsewhere on the page is heard too (React's portals): its keys are its own. */
export const keyInside = (e: React.KeyboardEvent) => e.currentTarget.contains(e.target as Node);
/** The keys of the whole flow: undo, redo, run it once. */
export function flowKeys(F: FlowApi, e: React.KeyboardEvent) {
  if (e.repeat && e.key === "Enter" && (e.ctrlKey || e.metaKey || (e.target as HTMLElement).tagName === "BUTTON")) { e.preventDefault(); e.stopPropagation(); return; } // held down it is one press: each run spends
  if (!keyInside(e)) return;
  if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
  const k = e.key.toLowerCase(), eat = () => { e.preventDefault(); e.stopPropagation(); };
  if (k === "z") { eat(); if (e.shiftKey) F.redo(); else F.undo(); } else if (k === "y") { eat(); F.redo(); } else if (k === "enter") { eat(); F.root?.closest("[data-flow]")?.querySelector<HTMLElement>(".fe-runbtn")?.click(); }
}
/** When a step opens, the keys go into it; when it closes, back to the step. */
export function useOpenFocus(open: string | null) {
  const F = useF(), was = useRef<string | null>(null);
  useEffect(() => {
    const n = open ? nodeEl(F, open) : null;
    if (n && (lastAt.type === "touch" || lastAt.type === "pen")) { n.focus({ preventScroll: true }); openedAt = performance.now(); } // no keyboard over it until a field is pressed
    else if (n) { if (!n.contains(document.activeElement) || document.activeElement === n) (n.querySelector<HTMLElement>("[contenteditable]") ?? n.querySelector<HTMLElement>(".fe-check input, .fe-check textarea, select, input:not(.fe-name), textarea.fe-lines"))?.focus({ preventScroll: true }); }
    else if (was.current && (document.activeElement === document.body || !document.activeElement)) nodeEl(F, was.current)?.focus({ preventScroll: true });
    was.current = open;
  }, [open, F]);
}
