import { useCallback, useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { Eraser, Grid3x3, Hand, Highlighter, Pen, Redo2, Undo2 } from "lucide-react";
import * as api from "@/lib/tauri";
import { plainError } from "@/lib/errors";
import { cleanItems, eraseAt, hits, toBoard, widthAt, zoomAt, type View } from "@/lib/board";
import { PAPERS, PAPER_COLOURS, PAPER_STEP, PRESSURES, densify, isLight, isScribble, pressureCurve, recognise, smoothStep, xyOf } from "@/lib/ink";
import type { Board, BoardItem, BoardShape, BoardStroke } from "@/lib/types";

type Stroke = BoardStroke & { t: "stroke" };

/** This window's name in `boards-changed`, so it skips reloading what it saved itself. */
const SOURCE = `w${Math.random().toString(36).slice(2)}`;
/** "ink" is the theme's text colour, so a board reads in light and dark. */
const COLOURS = ["ink", "#e5484d", "#2563eb", "#16a34a", "#eab308", "#9333ea"];
const SIZES = [2, 4, 8];
const HIGHLIGHT = 5; // a highlighter is this many times the pen's width
const ERASER_PX = 10;
const SAVE_MS = 400;
type Tool = "pen" | "highlighter" | "eraser" | "pan";
type Pt = { x: number; y: number };
const round = (n: number, k: number) => Math.round(n * k) / k;
const HOLD_MS = 550; // hold still this long at the end of a stroke to snap it to a shape
const HOLD_SLOP = 7; // screen px of wobble a hold allows
type Meta = Pick<Board, "paper" | "paperColor" | "touch" | "pressure">;
const META: Meta = { paper: "plain", paperColor: "", touch: "draw", pressure: "normal" };

function paintShape(ctx: CanvasRenderingContext2D, s: BoardShape, ink: string) {
  ctx.strokeStyle = s.c === "ink" ? ink : s.c;
  ctx.lineWidth = s.w;
  ctx.beginPath();
  if (s.k === "rect") ctx.rect(Math.min(s.x1, s.x2), Math.min(s.y1, s.y2), Math.abs(s.x2 - s.x1), Math.abs(s.y2 - s.y1));
  else if (s.k === "ellipse") ctx.ellipse((s.x1 + s.x2) / 2, (s.y1 + s.y2) / 2, Math.abs(s.x2 - s.x1) / 2, Math.abs(s.y2 - s.y1) / 2, 0, 0, 2 * Math.PI);
  else {
    ctx.moveTo(s.x1, s.y1);
    ctx.lineTo(s.x2, s.y2);
    if (s.k === "arrow") {
      const a = Math.atan2(s.y2 - s.y1, s.x2 - s.x1), h = Math.min(Math.hypot(s.x2 - s.x1, s.y2 - s.y1) * 0.3, 12 + s.w * 3);
      for (const d of [-0.5, 0.5]) { ctx.moveTo(s.x2, s.y2); ctx.lineTo(s.x2 - h * Math.cos(a + d), s.y2 - h * Math.sin(a + d)); }
    }
  }
  ctx.stroke();
}

function paint(ctx: CanvasRenderingContext2D, s: BoardStroke, ink: string) {
  const p = s.p;
  const colour = s.c === "ink" ? ink : s.c;
  ctx.strokeStyle = ctx.fillStyle = colour;
  if (s.e) {
    // One path at one width, so the see-through ink does not darken where segments meet.
    ctx.globalAlpha = 0.35;
    ctx.lineWidth = s.w;
    ctx.beginPath();
    ctx.moveTo(p[0], p[1]);
    for (let i = 3; i + 2 < p.length; i += 3) ctx.lineTo(p[i], p[i + 1]);
    if (p.length < 6) ctx.lineTo(p[0] + 0.01, p[1]);
    ctx.stroke();
    ctx.globalAlpha = 1;
    return;
  }
  if (p.length < 6) {
    ctx.beginPath();
    ctx.arc(p[0], p[1], widthAt(s.w, p[2]) / 2, 0, 2 * Math.PI);
    ctx.fill();
    return;
  }
  // Curves through the midpoints of the samples, each bent toward its sample, so far-apart samples do not show as corners.
  const n = p.length / 3;
  const mx = (k: number) => (p[k * 3] + p[k * 3 + 3]) / 2, my = (k: number) => (p[k * 3 + 1] + p[k * 3 + 4]) / 2;
  const piece = (k: number, draw: () => void) => {
    ctx.lineWidth = widthAt(s.w, p[k * 3 + 2]);
    ctx.beginPath();
    draw();
    ctx.stroke();
  };
  piece(0, () => { ctx.moveTo(p[0], p[1]); ctx.lineTo(mx(0), my(0)); });
  for (let k = 1; k < n - 1; k++) piece(k, () => { ctx.moveTo(mx(k - 1), my(k - 1)); ctx.quadraticCurveTo(p[k * 3], p[k * 3 + 1], mx(k), my(k)); });
  piece(n - 1, () => { ctx.moveTo(mx(n - 2), my(n - 2)); ctx.lineTo(p[(n - 1) * 3], p[(n - 1) * 3 + 1]); });
}

/** Paper: lines, a grid or dots every PAPER_STEP board units, over the part of the board in view. */
function paintPaper(ctx: CanvasRenderingContext2D, paper: Meta["paper"], v: View, w: number, h: number, ink: string) {
  if (paper === "plain" || PAPER_STEP * v.z < 6) return;
  const [x0, y0] = toBoard(v, 0, 0), [x1, y1] = toBoard(v, w, h);
  ctx.strokeStyle = ctx.fillStyle = ink;
  ctx.globalAlpha = 0.14;
  ctx.lineWidth = 1 / v.z;
  ctx.beginPath();
  const fx = Math.floor(x0 / PAPER_STEP) * PAPER_STEP, fy = Math.floor(y0 / PAPER_STEP) * PAPER_STEP;
  if (paper === "dots") {
    for (let y = fy; y <= y1; y += PAPER_STEP) for (let x = fx; x <= x1; x += PAPER_STEP) ctx.rect(x - 1 / v.z, y - 1 / v.z, 2 / v.z, 2 / v.z);
    ctx.fill();
  } else {
    for (let y = fy; y <= y1; y += PAPER_STEP) { ctx.moveTo(x0, y); ctx.lineTo(x1, y); }
    if (paper === "grid") for (let x = fx; x <= x1; x += PAPER_STEP) { ctx.moveTo(x, y0); ctx.lineTo(x, y1); }
    ctx.stroke();
  }
  ctx.globalAlpha = 1;
}

function paintItem(ctx: CanvasRenderingContext2D, it: BoardItem, ink: string) {
  if (it.t === "stroke") paint(ctx, it, ink);
  else if (it.t === "shape") paintShape(ctx, it, ink);
}

/**
 * A board as a tab (Workings phase 1, docs/WORKINGS.md): pen, highlighter,
 * eraser and pan on an endless canvas. One finger draws; two pan and zoom.
 * Saved whole, 400 ms after each change.
 *
 * shortcut: every change redraws every stroke; fine for a page of notes, cache
 * the settled strokes in a bitmap if large boards start to lag.
 */
export function BoardTab({ boardId }: { boardId: string }) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const strokes = useRef<BoardItem[]>([]);
  const draft = useRef<Stroke | null>(null);
  const view = useRef<View>({ x: 0, y: 0, z: 1 });
  const undo = useRef<BoardItem[][]>([]);
  const redo = useRef<BoardItem[][]>([]);
  const pointers = useRef(new Map<number, Pt>());
  const gesture = useRef<"draw" | "erase" | "pan" | "pinch" | null>(null);
  const eraseBase = useRef<BoardItem[]>([]);
  const raw = useRef<number[]>([]); // the pen's samples before smoothing
  const snap = useRef<BoardShape | null>(null); // the shape a held stroke turned into
  const holdTimer = useRef(0);
  const holdAt = useRef<Pt>({ x: 0, y: 0 });
  const metaRef = useRef<Meta>(META);
  const saveTimer = useRef(0);
  const frame = useRef(0);
  const [tool, setTool] = useState<Tool>("pen");
  const [colour, setColour] = useState(COLOURS[0]);
  const [size, setSize] = useState(SIZES[1]);
  const [meta, setMeta] = useState<Meta>(META);
  const [paperMenu, setPaperMenu] = useState(false);
  const [hist, setHist] = useState({ u: 0, r: 0 });
  const [state, setState] = useState<"loading" | "ready" | string>("loading");

  const draw = useCallback(() => {
    const cv = canvasRef.current;
    const ctx = cv?.getContext("2d");
    if (!cv || !ctx) return;
    const dpr = window.devicePixelRatio || 1;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, cv.width, cv.height);
    const v = view.current;
    ctx.setTransform(dpr * v.z, 0, 0, dpr * v.z, dpr * v.x, dpr * v.y);
    ctx.lineCap = ctx.lineJoin = "round";
    const light = isLight(metaRef.current.paperColor);
    const ink = light === null ? getComputedStyle(cv).getPropertyValue("--color-text").trim() || "#000" : light ? "#111827" : "#e5e7eb";
    paintPaper(ctx, metaRef.current.paper, v, cv.width / dpr, cv.height / dpr, ink);
    const live = snap.current ?? draft.current;
    const all = live ? [...strokes.current, live] : strokes.current;
    for (const s of all) if (s.t === "stroke" && s.e) paint(ctx, s, ink); // highlighter under the ink
    for (const s of all) if (!(s.t === "stroke" && s.e)) paintItem(ctx, s, ink);
  }, []);
  const redraw = useCallback(() => {
    if (!frame.current) frame.current = requestAnimationFrame(() => { frame.current = 0; draw(); });
  }, [draw]);

  const save = useCallback(() => {
    window.clearTimeout(saveTimer.current);
    saveTimer.current = 0;
    api.updateBoard(boardId, { items: strokes.current }, SOURCE).catch((e) => setState(plainError(e)));
  }, [boardId]);

  const commit = useCallback((next: BoardItem[]) => {
    if (next === strokes.current) return;
    undo.current = [...undo.current.slice(-99), strokes.current];
    redo.current = [];
    strokes.current = next;
    setHist({ u: undo.current.length, r: 0 });
    window.clearTimeout(saveTimer.current);
    saveTimer.current = window.setTimeout(save, SAVE_MS);
    redraw();
  }, [save, redraw]);

  const step = useCallback((back: boolean) => {
    const [from, to] = back ? [undo, redo] : [redo, undo];
    const prev = from.current.pop();
    if (!prev) return;
    to.current.push(strokes.current);
    strokes.current = prev;
    setHist({ u: undo.current.length, r: redo.current.length });
    window.clearTimeout(saveTimer.current);
    saveTimer.current = window.setTimeout(save, SAVE_MS);
    redraw();
  }, [save, redraw]);

  // Load, and reload when another window or the API changes it (unless a save of ours is pending).
  useEffect(() => {
    let live = true;
    const load = () =>
      api.getBoard(boardId).then((b) => {
        if (!live) return;
        strokes.current = cleanItems(b.items ?? b.strokes?.map((x) => ({ ...x, t: "stroke" as const })));
        metaRef.current = { paper: b.paper, paperColor: b.paperColor, touch: b.touch, pressure: b.pressure };
        setMeta(metaRef.current);
        undo.current = [];
        redo.current = [];
        setHist({ u: 0, r: 0 });
        setState("ready");
        redraw();
      }).catch((e) => live && setState(plainError(e)));
    void load();
    const un = api.onBoardsChanged(({ id, deleted, source }) => {
      if (id === boardId && !deleted && source !== SOURCE && !saveTimer.current) void load();
    });
    return () => {
      live = false;
      void un.then((f) => f());
      if (saveTimer.current) save();
    };
  }, [boardId, redraw, save]);

  // Size the canvas to its pane; wheel and Safari's pinch need listeners that can preventDefault.
  useEffect(() => {
    const wrap = wrapRef.current, cv = canvasRef.current;
    if (!wrap || !cv) return;
    const ro = new ResizeObserver(() => {
      const dpr = window.devicePixelRatio || 1;
      cv.width = Math.round(wrap.clientWidth * dpr);
      cv.height = Math.round(wrap.clientHeight * dpr);
      draw();
    });
    ro.observe(wrap);
    const at = (e: { clientX: number; clientY: number }): Pt => {
      const r = cv.getBoundingClientRect();
      return { x: e.clientX - r.left, y: e.clientY - r.top };
    };
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const v = view.current, p = at(e);
      // A trackpad pinch arrives as a wheel with ctrl held.
      view.current = e.ctrlKey || e.metaKey ? zoomAt(v, p.x, p.y, Math.exp(-e.deltaY * 0.01)) : { ...v, x: v.x - e.deltaX, y: v.y - e.deltaY };
      redraw();
    };
    let scale = 1;
    const onGesture = (e: Event) => {
      e.preventDefault();
      const g = e as Event & { scale: number; clientX: number; clientY: number };
      if (e.type === "gesturestart") scale = 1;
      const p = at(g);
      view.current = zoomAt(view.current, p.x, p.y, g.scale / scale);
      scale = g.scale;
      redraw();
    };
    cv.addEventListener("wheel", onWheel, { passive: false });
    cv.addEventListener("gesturestart", onGesture);
    cv.addEventListener("gesturechange", onGesture);
    return () => {
      ro.disconnect();
      cv.removeEventListener("wheel", onWheel);
      cv.removeEventListener("gesturestart", onGesture);
      cv.removeEventListener("gesturechange", onGesture);
      cancelAnimationFrame(frame.current);
      frame.current = 0;
    };
  }, [draw, redraw]);

  const at = (e: { clientX: number; clientY: number }): Pt => {
    const r = canvasRef.current!.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  };
  const touchPair = () => {
    const [a, b] = [...pointers.current.values()];
    return { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, d: Math.hypot(a.x - b.x, a.y - b.y) || 1 };
  };
  const addPoint = (s: Stroke, e: { clientX: number; clientY: number; pressure: number }, pen: boolean) => {
    const p = at(e);
    const [x, y] = toBoard(view.current, p.x, p.y);
    // A pen's line is steadied as it is drawn (a causal low-pass, so a long stroke never refilters); a highlighter is not.
    if (s.e) { s.p.push(round(x, 10), round(y, 10), 0.5); return; }
    raw.current.push(x, y, pen ? pressureCurve(e.pressure, metaRef.current.pressure) : 0.5);
    smoothStep(raw.current, s.p);
    for (let i = s.p.length - 3; i < s.p.length; i++) s.p[i] = round(s.p[i], i % 3 === 2 ? 100 : 10);
  };
  const stopHold = () => { window.clearTimeout(holdTimer.current); holdTimer.current = 0; };
  const startHold = () => {
    stopHold();
    holdTimer.current = window.setTimeout(() => {
      const s = draft.current;
      const r = s && !s.e && recognise(s.p);
      if (s && r) { snap.current = { t: "shape", c: s.c, w: s.w, ...r }; redraw(); }
    }, HOLD_MS);
  };

  const onDown = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    e.currentTarget.setPointerCapture(e.pointerId);
    wrapRef.current?.focus({ preventScroll: true });
    pointers.current.set(e.pointerId, at(e));
    if (e.pointerType === "touch" && pointers.current.size >= 2) {
      // A second finger: the stroke the first one started was the start of a pinch.
      draft.current = snap.current = null;
      stopHold();
      if (gesture.current === "erase") strokes.current = eraseBase.current;
      gesture.current = "pinch";
      redraw();
      return;
    }
    if (pointers.current.size > 1) return;
    const pen = e.pointerType === "pen";
    if (e.button === 1 || tool === "pan") gesture.current = "pan";
    else if (tool === "eraser" || (e.buttons & 32) !== 0) {
      gesture.current = "erase";
      eraseBase.current = strokes.current;
      onMove(e);
    } else {
      gesture.current = "draw";
      const hl = tool === "highlighter";
      draft.current = { t: "stroke", c: colour, w: hl ? size * HIGHLIGHT : size, p: [], ...(hl ? { e: true } : {}) };
      raw.current = [];
      snap.current = null;
      addPoint(draft.current, e, pen);
      holdAt.current = at(e);
      if (!hl) startHold();
      redraw();
    }
  };

  const onMove = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    const last = pointers.current.get(e.pointerId);
    if (!last) return;
    const p = at(e);
    if (gesture.current === "pinch") {
      if (pointers.current.size < 2) return;
      const before = touchPair();
      pointers.current.set(e.pointerId, p);
      const after = touchPair();
      const v = zoomAt(view.current, before.x, before.y, after.d / before.d);
      view.current = { ...v, x: v.x + after.x - before.x, y: v.y + after.y - before.y };
      redraw();
      return;
    }
    pointers.current.set(e.pointerId, p);
    if (gesture.current === "pan") {
      view.current = { ...view.current, x: view.current.x + p.x - last.x, y: view.current.y + p.y - last.y };
      redraw();
    } else if (gesture.current === "erase") {
      const [x, y] = toBoard(view.current, p.x, p.y);
      strokes.current = eraseAt(strokes.current, x, y, ERASER_PX / view.current.z);
      redraw();
    } else if (gesture.current === "draw" && draft.current) {
      if (snap.current) return; // snapped: the shape stays as it is until the pen lifts
      const pen = e.pointerType === "pen";
      // A pen reports far more points than frames; keep them all for a smooth line.
      for (const c of e.nativeEvent.getCoalescedEvents?.() ?? [e.nativeEvent]) addPoint(draft.current, c, pen);
      if (Math.hypot(p.x - holdAt.current.x, p.y - holdAt.current.y) > HOLD_SLOP) { holdAt.current = p; if (!draft.current.e) startHold(); }
      redraw();
    }
  };

  const onUp = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    pointers.current.delete(e.pointerId);
    const g = gesture.current;
    if (g === "pinch") {
      // Lifting one of two fingers ends the pinch; the one left does not start drawing.
      if (pointers.current.size === 0) gesture.current = null;
      return;
    }
    if (pointers.current.size > 0) return;
    gesture.current = null;
    stopHold();
    if (g === "draw" && draft.current) {
      const s = draft.current, shape = snap.current;
      draft.current = snap.current = null;
      if (e.type === "pointercancel") redraw();
      else if (shape) commit([...strokes.current, shape]);
      else if (!s.e && isScribble(s.p)) {
        // Scrubbing out: whatever the scribble crossed goes, and the scribble itself is not kept.
        const reach = 3 / view.current.z;
        const along = densify(xyOf(s.p), 6 / view.current.z);
        const left = strokes.current.filter((it) => !along.some(([x, y]) => hits(it, x, y, reach)));
        if (left.length < strokes.current.length) { commit(left); redraw(); } else commit([...strokes.current, s]);
      } else commit([...strokes.current, s]);
    } else if (g === "erase") {
      const after = strokes.current;
      strokes.current = eraseBase.current;
      commit(after); // nothing erased: the same array, so no undo step and no save
    }
  };

  const setBoard = (patch: Partial<Meta>) => {
    metaRef.current = { ...metaRef.current, ...patch };
    setMeta(metaRef.current);
    redraw();
    api.updateBoard(boardId, patch, SOURCE).catch((e) => setState(plainError(e)));
  };

  const onKey = (e: React.KeyboardEvent) => {
    if (!(e.ctrlKey || e.metaKey)) return;
    const k = e.key.toLowerCase();
    if (k === "z" || k === "y") {
      e.preventDefault();
      step(k === "z" && !e.shiftKey);
    }
  };

  const toolButton = (t: Tool, label: string, Icon: typeof Pen) => (
    <button type="button" aria-label={label} title={label} aria-pressed={tool === t} onClick={() => setTool(t)}
      className={`rounded p-1.5 ${tool === t ? "bg-[color-mix(in_srgb,var(--color-accent)_18%,transparent)] text-[var(--color-accent)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}>
      <Icon size={15} />
    </button>
  );
  const divider = <span className="mx-1 h-5 w-px bg-[var(--color-border)]" aria-hidden />;

  return (
    <div ref={wrapRef} data-board-tab={boardId} tabIndex={-1} onKeyDown={onKey}
      style={meta.paperColor ? { background: meta.paperColor } : undefined}
      className="relative min-h-0 flex-1 overflow-hidden bg-[var(--color-bg)] outline-none">
      <canvas
        ref={canvasRef}
        aria-label="Drawing board"
        className="absolute inset-0 h-full w-full"
        style={{ touchAction: "none", cursor: tool === "pan" ? "grab" : tool === "eraser" ? "cell" : "crosshair" }}
        onPointerDown={onDown}
        onPointerMove={onMove}
        onPointerUp={onUp}
        onPointerCancel={onUp}
        onContextMenu={(e) => e.preventDefault()}
      />
      <div role="toolbar" aria-label="Board tools"
        className="absolute left-1/2 top-2 flex w-max max-w-[calc(100%-1rem)] -translate-x-1/2 flex-wrap items-center gap-0.5 rounded-lg border border-[var(--color-border)] bg-[var(--color-panel)] px-1.5 py-1 shadow-sm">
        {toolButton("pen", "Pen", Pen)}
        {toolButton("highlighter", "Highlighter", Highlighter)}
        {toolButton("eraser", "Eraser", Eraser)}
        {toolButton("pan", "Pan", Hand)}
        {divider}
        {COLOURS.map((c) => (
          <button key={c} type="button" aria-label={c === "ink" ? "Ink colour" : `Colour ${c}`} aria-pressed={colour === c}
            onClick={() => { setColour(c); if (tool === "eraser" || tool === "pan") setTool("pen"); }}
            className={`m-0.5 h-5 w-5 rounded-full border-2 ${colour === c ? "border-[var(--color-accent)]" : "border-transparent"}`}>
            <span className="block h-full w-full rounded-full" style={{ background: c === "ink" ? "var(--color-text)" : c }} />
          </button>
        ))}
        {divider}
        {SIZES.map((s) => (
          <button key={s} type="button" aria-label={`Size ${s}`} aria-pressed={size === s} onClick={() => setSize(s)}
            className={`flex h-7 w-7 items-center justify-center rounded ${size === s ? "bg-[color-mix(in_srgb,var(--color-accent)_18%,transparent)]" : ""}`}>
            <span className="rounded-full bg-[var(--color-text)]" style={{ width: s + 2, height: s + 2 }} />
          </button>
        ))}
        {divider}
        <button type="button" aria-label="Undo" title="Undo (Ctrl+Z)" disabled={!hist.u} onClick={() => step(true)}
          className="rounded p-1.5 text-[var(--color-text-muted)] hover:text-[var(--color-text)] disabled:opacity-40"><Undo2 size={15} /></button>
        <button type="button" aria-label="Redo" title="Redo (Ctrl+Shift+Z)" disabled={!hist.r} onClick={() => step(false)}
          className="rounded p-1.5 text-[var(--color-text-muted)] hover:text-[var(--color-text)] disabled:opacity-40"><Redo2 size={15} /></button>
        {divider}
        <button type="button" aria-label="Paper and pen" title="Paper and pen" aria-pressed={paperMenu} onClick={() => setPaperMenu((m) => !m)}
          className={`rounded p-1.5 ${paperMenu ? "text-[var(--color-accent)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}><Grid3x3 size={15} /></button>
      </div>
      {paperMenu && (
        <div role="group" aria-label="Paper and pen"
          className="absolute left-1/2 top-12 flex w-max max-w-[calc(100%-1rem)] -translate-x-1/2 flex-col gap-1.5 rounded-lg border border-[var(--color-border)] bg-[var(--color-panel)] p-2 text-xs shadow-md">
          <div className="flex items-center gap-1">
            <span className="w-14 text-[var(--color-text-muted)]">Paper</span>
            {PAPERS.map((p) => (
              <button key={p} type="button" aria-pressed={meta.paper === p} onClick={() => setBoard({ paper: p })}
                className={`rounded px-2 py-0.5 capitalize ${meta.paper === p ? "bg-[color-mix(in_srgb,var(--color-accent)_18%,transparent)] text-[var(--color-accent)]" : "text-[var(--color-text-muted)]"}`}>{p}</button>
            ))}
          </div>
          <div className="flex items-center gap-1">
            <span className="w-14 text-[var(--color-text-muted)]">Colour</span>
            {PAPER_COLOURS.map((c) => (
              <button key={c || "theme"} type="button" aria-label={c ? `Paper colour ${c}` : "Theme paper colour"} aria-pressed={meta.paperColor === c} onClick={() => setBoard({ paperColor: c })}
                className={`h-5 w-5 rounded-full border-2 ${meta.paperColor === c ? "border-[var(--color-accent)]" : "border-[var(--color-border)]"}`} style={{ background: c || "var(--color-bg)" }} />
            ))}
          </div>
          <div className="flex items-center gap-1">
            <span className="w-14 text-[var(--color-text-muted)]">Pressure</span>
            {PRESSURES.map((p) => (
              <button key={p} type="button" aria-pressed={meta.pressure === p} onClick={() => setBoard({ pressure: p })}
                className={`rounded px-2 py-0.5 capitalize ${meta.pressure === p ? "bg-[color-mix(in_srgb,var(--color-accent)_18%,transparent)] text-[var(--color-accent)]" : "text-[var(--color-text-muted)]"}`}>{p}</button>
            ))}
          </div>
        </div>
      )}
      {state !== "ready" && (
        <p className="absolute inset-x-0 top-14 text-center text-xs text-[var(--color-text-muted)]">
          {state === "loading" ? "Loading the board…" : state}
        </p>
      )}
    </div>
  );
}
