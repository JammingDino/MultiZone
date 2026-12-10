import { useCallback, useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { Eraser, Hand, Highlighter, Pen, Redo2, Undo2 } from "lucide-react";
import * as api from "@/lib/tauri";
import { plainError } from "@/lib/errors";
import { cleanItems, eraseAt, toBoard, widthAt, zoomAt, type View } from "@/lib/board";
import type { BoardItem, BoardStroke } from "@/lib/types";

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
  for (let i = 0; i + 5 < p.length; i += 3) {
    ctx.lineWidth = widthAt(s.w, (p[i + 2] + p[i + 5]) / 2);
    ctx.beginPath();
    ctx.moveTo(p[i], p[i + 1]);
    ctx.lineTo(p[i + 3], p[i + 4]);
    ctx.stroke();
  }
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
  const saveTimer = useRef(0);
  const frame = useRef(0);
  const [tool, setTool] = useState<Tool>("pen");
  const [colour, setColour] = useState(COLOURS[0]);
  const [size, setSize] = useState(SIZES[1]);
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
    const ink = getComputedStyle(cv).getPropertyValue("--color-text").trim() || "#000";
    const all = draft.current ? [...strokes.current, draft.current] : strokes.current;
    for (const s of all) if (s.t === "stroke" && s.e) paint(ctx, s, ink); // highlighter under the ink
    for (const s of all) if (s.t === "stroke" && !s.e) paint(ctx, s, ink);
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
    s.p.push(round(x, 10), round(y, 10), s.e || !pen ? 0.5 : round(e.pressure, 100));
  };

  const onDown = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    e.currentTarget.setPointerCapture(e.pointerId);
    wrapRef.current?.focus({ preventScroll: true });
    pointers.current.set(e.pointerId, at(e));
    if (e.pointerType === "touch" && pointers.current.size >= 2) {
      // A second finger: the stroke the first one started was the start of a pinch.
      draft.current = null;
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
      addPoint(draft.current, e, pen);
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
      const pen = e.pointerType === "pen";
      // A pen reports far more points than frames; keep them all for a smooth line.
      for (const c of e.nativeEvent.getCoalescedEvents?.() ?? [e.nativeEvent]) addPoint(draft.current, c, pen);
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
    if (g === "draw" && draft.current) {
      const s = draft.current;
      draft.current = null;
      if (e.type !== "pointercancel") commit([...strokes.current, s]);
      else redraw();
    } else if (g === "erase") {
      const after = strokes.current;
      strokes.current = eraseBase.current;
      commit(after); // nothing erased: the same array, so no undo step and no save
    }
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
      </div>
      {state !== "ready" && (
        <p className="absolute inset-x-0 top-14 text-center text-xs text-[var(--color-text-muted)]">
          {state === "loading" ? "Loading the board…" : state}
        </p>
      )}
    </div>
  );
}
