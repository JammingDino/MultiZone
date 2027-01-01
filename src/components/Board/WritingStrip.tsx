// The original's zoom pad (Samsung Notes'): a strip along the bottom shows a small box of the board, enlarged; what is
// written in it lands in that box at its true size. Lifting near the strip's right end moves the box on along the line,
// and past the line's end back to its start, a line down. A finger dragged on the strip slides the box.
import { useEffect, useRef, useState, type MutableRefObject, type PointerEvent as ReactPointerEvent } from "react";
import { ChevronLeft, ChevronRight, CornerDownLeft, Minus, Plus, X } from "lucide-react";
import type { BoardItem, BoardStroke } from "@/lib/types";

type Stroke = BoardStroke & { t: "stroke" };
import { bounds, type Box, type Units, type View } from "@/lib/board";
import { paintItem } from "./paint";

const boxes = new WeakMap<BoardItem, Box>();
const boxOf = (it: BoardItem) => { let b = boxes.get(it); if (!b) boxes.set(it, (b = bounds(it))); return b; };

export interface StripBox { x: number; y: number; w: number; h: number; mag: number; lineX: number; lineEnd: number }
export interface StripHost {
  items(): BoardItem[];
  ink(): string;
  paper(): string;
  units(): Units;
  view(): View;
  setView(v: View): void;
  /** The board canvas's size in CSS pixels. */
  size(): [number, number];
  /** A new stroke with the tool's colour, width and look, no points yet. */
  stroke(): Stroke;
  /** Whether a finger writes in the strip (else it slides the box), as the board's One finger setting says. */
  touchWrites(): boolean;
  /** A touch that is the hand of whoever holds the pen, by the board's own rule; a pen is noted as here. */
  resting(e: ReactPointerEvent): boolean;
  /** Whether this pointer rubs out (the eraser in hand, or the pen's eraser end), and the rubbing: board units, `px` as in `add`. */
  rubs(e: ReactPointerEvent): boolean;
  rubAt(x: number, y: number, px: number): void;
  rubTo(x: number, y: number, px: number): void;
  rubEnd(): void;
  /** The pressure to record for this sample (0-1). */
  pressure(e: ReactPointerEvent): number;
  /** Finish and keep a stroke written in the strip; `px` is a screen pixel in board units at the strip's size. */
  add(s: Stroke, px: number): void;
  redraw(): void;
}

/** A fresh box a fifth of the way into the view, writing at three times the board's size on screen. */
export function openBox(host: StripHost, stripW: number, stripH: number): StripBox {
  const v = host.view(), [W, H] = host.size(), mag = Math.min(40, Math.max(0.2, v.z * 3));
  const x = (W * 0.18 - v.x) / v.z, y = (H * 0.2 - v.y) / v.z;
  return { x, y, w: stripW / mag, h: stripH / mag, mag, lineX: x, lineEnd: Math.max(x + (stripW / mag) * 1.5, (W - 40 - v.x) / v.z) };
}

export function WritingStrip({ host, box, repaint, onClose }: { host: StripHost; box: MutableRefObject<StripBox | null>; repaint: MutableRefObject<(() => void) | null>; onClose(): void }) {
  const cvRef = useRef<HTMLCanvasElement>(null);
  const live = useRef<{ id: number; s: Stroke; touch: boolean } | null>(null);
  const slide = useRef<{ id: number; x: number; y: number; bx: number; by: number } | null>(null);
  const rubbing = useRef<number | null>(null);
  const [mag, setMag] = useState(box.current?.mag ?? 3);
  const under = useRef<{ bmp: HTMLCanvasElement; items: BoardItem[]; key: string } | null>(null);

  const paint = () => {
    const cv = cvRef.current, b = box.current, ctx = cv?.getContext("2d");
    if (!cv || !b || !ctx) return;
    const d = Math.min(devicePixelRatio || 1, 2), W = Math.round(cv.clientWidth * d), H = Math.round(cv.clientHeight * d);
    if (cv.width !== W || cv.height !== H) { cv.width = W; cv.height = H; }
    b.w = cv.clientWidth / b.mag; b.h = cv.clientHeight / b.mag;
    // shortcut: a picture that finishes loading after the bitmap was made shows once the box or the board changes.
    // What is on the board under the box is painted once into a bitmap (only the items that reach the box); a stroke being
    // written is drawn over that, so each pen sample paints one stroke, not the board.
    const items = host.items(), key = `${b.x}|${b.y}|${b.mag}|${W}x${H}|${host.paper()}|${host.ink()}`;
    let c = under.current;
    if (!c || c.items !== items || c.key !== key) {
      const bmp = c?.bmp ?? document.createElement("canvas"), bc = bmp.getContext("2d")!;
      bmp.width = W; bmp.height = H;
      bc.fillStyle = host.paper(); bc.fillRect(0, 0, W, H);
      bc.strokeStyle = "#4f6bff44"; bc.lineWidth = 1; // a line to write on, two thirds down
      bc.beginPath(); bc.moveTo(0, Math.round(H * 0.68) + 0.5); bc.lineTo(W, Math.round(H * 0.68) + 0.5); bc.stroke();
      bc.setTransform(b.mag * d, 0, 0, b.mag * d, -b.x * b.mag * d, -b.y * b.mag * d);
      bc.lineCap = bc.lineJoin = "round";
      const [x1, y1] = [b.x + W / d / b.mag, b.y + H / d / b.mag];
      const near = items.filter((it) => { const q = boxOf(it); return q[2] >= b.x && q[0] <= x1 && q[3] >= b.y && q[1] <= y1; }), hl = (it: BoardItem) => it.t === "stroke" && !!it.e;
      for (const it of [...near.filter(hl), ...near.filter((it) => !hl(it))]) paintItem(bc, it, host.ink(), host.units()); // highlighter under the ink, as on the board
      c = under.current = { bmp, items, key };
    }
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.drawImage(c.bmp, 0, 0);
    ctx.setTransform(b.mag * d, 0, 0, b.mag * d, -b.x * b.mag * d, -b.y * b.mag * d);
    ctx.lineCap = ctx.lineJoin = "round";
    if (live.current?.s.p.length) paintItem(ctx, { ...live.current.s }, host.ink(), host.units());
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.fillStyle = "#4f6bff12"; ctx.fillRect(W * 0.8, 0, W * 0.2, H); // lift here and the box moves on
  };
  const moved = () => { keepInView(); paint(); host.redraw(); };
  /** The view follows the box when it leaves it. */
  const keepInView = () => {
    const b = box.current; if (!b) return;
    const v = host.view(), [W, H] = host.size(), room = H - (cvRef.current?.parentElement?.offsetHeight ?? 0) - 16;
    const [x0, y0, x1, y1] = [b.x * v.z + v.x, b.y * v.z + v.y, (b.x + b.w) * v.z + v.x, (b.y + b.h) * v.z + v.y];
    const dx = x0 < 70 ? 70 - x0 : x1 > W - 20 ? W - 20 - x1 : 0, dy = y0 < 70 ? 70 - y0 : y1 > room ? room - y1 : 0;
    if (dx || dy) host.setView({ ...v, x: v.x + dx, y: v.y + dy });
  };
  const advance = () => { const b = box.current!; b.x += b.w * 0.6; if (b.x + b.w * 0.4 > b.lineEnd) newLine(); else moved(); };
  const back = () => { const b = box.current!; b.x = Math.max(b.lineX, b.x - b.w * 0.6); moved(); };
  const newLine = () => { const b = box.current!; b.x = b.lineX; b.y += b.h * 0.8; moved(); };
  const zoom = (f: number) => {
    const b = box.current!, cy = b.y + b.h * 0.68; // the writing line stays put
    b.mag = Math.min(40, Math.max(0.2, b.mag * f)); setMag(b.mag);
    b.w = (cvRef.current?.clientWidth ?? 0) / b.mag; b.h = (cvRef.current?.clientHeight ?? 0) / b.mag; b.y = cy - b.h * 0.68;
    moved();
  };
  repaint.current = paint;
  useEffect(() => {
    const cv = cvRef.current; if (!cv) return;
    const ro = new ResizeObserver(() => { paint(); host.redraw(); });
    ro.observe(cv);
    keepInView(); paint(); host.redraw();
    return () => { ro.disconnect(); repaint.current = null; if (rubbing.current !== null) host.rubEnd(); /* closed in the middle of a rub: it ends here */ };
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const toBoard = (e: ReactPointerEvent): [number, number] => { const r = cvRef.current!.getBoundingClientRect(), b = box.current!; return [b.x + (e.clientX - r.left) / b.mag, b.y + (e.clientY - r.top) / b.mag]; };
  const onDown = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    if (host.resting(e)) return;
    if (e.pointerType === "pen") { // the hand was down first: what it had begun is undone
      if (slide.current) { box.current!.x = slide.current.bx; box.current!.y = slide.current.by; slide.current = null; host.redraw(); }
      if (live.current?.touch) live.current = null;
    }
    if (e.pointerType === "touch" && !host.touchWrites()) { slide.current = { id: e.pointerId, x: e.clientX, y: e.clientY, bx: box.current!.x, by: box.current!.y }; return; }
    if (live.current || rubbing.current !== null) return;
    const [x, y] = toBoard(e);
    if (host.rubs(e)) { rubbing.current = e.pointerId; host.rubAt(x, y, 1 / box.current!.mag); paint(); return; }
    if (e.button > 0) return;
    const s = host.stroke();
    s.p = [x, y, host.pressure(e)];
    live.current = { id: e.pointerId, s, touch: e.pointerType === "touch" };
    paint();
  };
  const onMove = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    const sl = slide.current, b = box.current!;
    if (e.pointerType === "pen") host.resting(e);
    if (sl && e.pointerId === sl.id) { b.x = sl.bx - (e.clientX - sl.x) / b.mag; b.y = sl.by - (e.clientY - sl.y) / b.mag; paint(); host.redraw(); return; }
    if (rubbing.current === e.pointerId) { host.rubTo(...toBoard(e), 1 / b.mag); paint(); return; }
    const l = live.current; if (!l || e.pointerId !== l.id) return;
    const evs = e.nativeEvent.getCoalescedEvents?.() ?? [];
    for (const q of evs.length ? evs : [e.nativeEvent]) { const [x, y] = toBoard(q as unknown as ReactPointerEvent); l.s.p.push(x, y, host.pressure(e)); }
    paint();
  };
  const onUp = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    const sl = slide.current, b = box.current!;
    if (sl && e.pointerId === sl.id) { slide.current = null; b.lineX = b.x; keepInView(); return; }
    if (rubbing.current === e.pointerId) { rubbing.current = null; host.rubEnd(); paint(); return; }
    const l = live.current; if (!l || e.pointerId !== l.id) return;
    live.current = null;
    if ((e.type !== "pointercancel" || !l.touch) && l.s.p.length >= 3) /* a pen's line the system takes away stays, as on the board */ host.add(l.s, 1 / b.mag);
    const r = cvRef.current!.getBoundingClientRect();
    if (e.type !== "pointercancel" && e.clientX - r.left > r.width * 0.8) advance(); // written up to the end: on along the line
    else { paint(); host.redraw(); }
  };

  const btn = "grid h-7 w-7 place-items-center rounded-md text-[var(--color-text-muted)] hover:bg-[var(--color-bg)] hover:text-[var(--color-text)]";
  return (
    <div role="region" aria-label="Zoom pad" className="absolute inset-x-2 bottom-2 z-20 flex h-[min(34%,220px)] flex-col overflow-hidden mz-ink rounded-2xl bg-[var(--color-panel)]">
      <div className="flex items-center gap-0.5 px-1.5 py-1 text-xs">
        <button type="button" aria-label="Back along the line" title="Back along the line" onClick={back} className={btn}><ChevronLeft size={15} /></button>
        <button type="button" aria-label="On along the line" title="On along the line" onClick={advance} className={btn}><ChevronRight size={15} /></button>
        <button type="button" aria-label="New line" title="New line" onClick={newLine} className={btn}><CornerDownLeft size={14} /></button>
        <span className="flex-1" />
        <button type="button" aria-label="Smaller writing" title="Smaller writing" onClick={() => zoom(1 / 1.25)} className={btn}><Minus size={14} /></button>
        <span className="w-10 text-center tabular-nums text-[var(--color-text-muted)]">{Math.round(mag * 100)}%</span>
        <button type="button" aria-label="Larger writing" title="Larger writing" onClick={() => zoom(1.25)} className={btn}><Plus size={14} /></button>
        <button type="button" aria-label="Close the zoom pad" title="Close the zoom pad" onClick={onClose} className={btn}><X size={14} /></button>
      </div>
      <canvas ref={cvRef} aria-label="Write here" className="min-h-0 flex-1" style={{ touchAction: "none", cursor: "crosshair" }}
        onPointerDown={onDown} onPointerMove={onMove} onPointerUp={onUp} onPointerCancel={onUp} />
    </div>
  );
}
