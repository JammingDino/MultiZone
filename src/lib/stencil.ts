// The original's stencils (as OneNote has them): a ruler or a protractor laid over the board from the zoom bar, moved
// by dragging, turned by its knob, drawn along with the pen. Not part of the board: never saved, undone or exported.
// It sits at a place on the board but is drawn the same size on screen whatever the zoom, like a ruler held over paper.
import type { View } from "./board.ts";

export type StencilKind = "ruler" | "protractor";
/** Where a stencil is: its middle (the protractor's centre) in board units, and its turn, clockwise on screen. */
export interface Stencil { kind: StencilKind; x: number; y: number; ang: number }
/** What a press lands on: the knob, the body (drag to move), or an edge to draw along. */
export type StencilHit = { what: "knob" } | { what: "body" } | { what: "edge"; kind: "edge" | "arc" | "base"; side: 1 | -1 };

export const RULER_LEN = 860, RULER_W = 78, PROT_R = 210, KNOB_R = 17, SNAP_PX = 18; // screen px, the original's

const frame = (s: Stencil, v: View) => ({ cx: s.x * v.z + v.x, cy: s.y * v.z + v.y, ux: Math.cos(s.ang), uy: Math.sin(s.ang) });
/** A screen point in the stencil's own frame: along it, and across it (down the page is +). */
export function local(s: Stencil, v: View, sx: number, sy: number): [number, number] {
  const f = frame(s, v), dx = sx - f.cx, dy = sy - f.cy;
  return [dx * f.ux + dy * f.uy, -dx * f.uy + dy * f.ux];
}
export function toScreen(s: Stencil, v: View, lx: number, ly: number): [number, number] {
  const f = frame(s, v);
  return [f.cx + lx * f.ux - ly * f.uy, f.cy + lx * f.uy + ly * f.ux];
}
export const knobAt = (s: Stencil): [number, number] => (s.kind === "ruler" ? [RULER_LEN / 2 - 34, 0] : [0, -PROT_R * 0.42]);

export function stencilHit(s: Stencil, v: View, sx: number, sy: number): StencilHit | null {
  const [lx, ly] = local(s, v, sx, sy), [kx, ky] = knobAt(s);
  if (Math.hypot(lx - kx, ly - ky) <= KNOB_R + 6) return { what: "knob" };
  if (s.kind === "ruler") {
    if (Math.abs(lx) <= RULER_LEN / 2 + SNAP_PX) {
      if (Math.abs(ly + RULER_W / 2) <= SNAP_PX) return { what: "edge", kind: "edge", side: -1 };
      if (Math.abs(ly - RULER_W / 2) <= SNAP_PX) return { what: "edge", kind: "edge", side: 1 };
    }
    return Math.abs(lx) <= RULER_LEN / 2 && Math.abs(ly) <= RULER_W / 2 ? { what: "body" } : null;
  }
  const d = Math.hypot(lx, ly);
  if (ly <= SNAP_PX && Math.abs(d - PROT_R) <= SNAP_PX) return { what: "edge", kind: "arc", side: d >= PROT_R ? 1 : -1 };
  if (Math.abs(ly) <= SNAP_PX && Math.abs(lx) <= PROT_R) return { what: "edge", kind: "base", side: ly >= 0 ? 1 : -1 };
  return ly <= 0 && d <= PROT_R ? { what: "body" } : null;
}

/** The screen point the pen is put on while it follows an edge, set off by `off` (half the nib) so the ink lies against
 *  the edge; for the protractor's curve also the angle read there, in degrees. */
export function followEdge(s: Stencil, v: View, h: Extract<StencilHit, { what: "edge" }>, off: number, sx: number, sy: number): { p: [number, number]; deg?: number } {
  const [lx, ly] = local(s, v, sx, sy);
  if (h.kind === "edge") return { p: toScreen(s, v, lx, h.side * (RULER_W / 2 + off)) };
  if (h.kind === "base") return { p: toScreen(s, v, lx, h.side * off) };
  const a = Math.atan2(ly, lx), r = PROT_R + h.side * off, deg = ((-a * 180) / Math.PI + 360) % 360;
  return { p: toScreen(s, v, r * Math.cos(a), r * Math.sin(a)), deg };
}

/** A turn dragged by the knob, in whole degrees, kept square and to 15 degree steps within 2 degrees of them. */
export function snapTurn(a: number): number {
  let deg = (-a * 180) / Math.PI;
  const near = Math.round(deg / 15) * 15;
  deg = Math.abs(deg - near) < 2 ? near : Math.round(deg);
  const r = (-deg * Math.PI) / 180;
  return Math.atan2(Math.sin(r), Math.cos(r));
}

const niceStep = (min: number) => { const e = 10 ** Math.floor(Math.log10(min)); for (const m of [1, 2, 5, 10]) if (m * e >= min) return m * e; return 10 * e; };

/** Paint the stencil in screen pixels (the context's transform is the page's pixel ratio only). `perPx`: board units
 *  (in the board's unit) per screen pixel, for the ruler's marks. */
export function paintStencil(ctx: CanvasRenderingContext2D, s: Stencil, v: View, dark: boolean, perPx: number, unit: string, readout?: { text: string; x: number; y: number }) {
  const ink = dark ? "#e8ebf2" : "#1d2230", fill = dark ? "rgba(125,146,255,0.16)" : "rgba(79,107,255,0.10)", edge = dark ? "rgba(125,146,255,0.75)" : "rgba(79,107,255,0.7)";
  const f = frame(s, v);
  ctx.save();
  ctx.translate(f.cx, f.cy); ctx.rotate(s.ang);
  ctx.setLineDash([]); ctx.fillStyle = fill; ctx.strokeStyle = edge; ctx.lineWidth = 1.5;
  ctx.beginPath();
  if (s.kind === "ruler") ctx.rect(-RULER_LEN / 2, -RULER_W / 2, RULER_LEN, RULER_W);
  else { ctx.moveTo(-PROT_R, 0); ctx.arc(0, 0, PROT_R, Math.PI, 0); ctx.closePath(); }
  ctx.fill(); ctx.stroke();
  ctx.strokeStyle = ctx.fillStyle = ink; ctx.lineWidth = 1; ctx.font = "10px system-ui, sans-serif";
  ctx.beginPath();
  if (s.kind === "ruler") { // marks in the board's unit from the left-hand end, along both edges
    const step = niceStep(perPx * 7), px = step / perPx, n = Math.floor(RULER_LEN / px);
    for (let i = 0; i <= n; i++) {
      const x = -RULER_LEN / 2 + i * px, len = i % 10 === 0 ? 16 : i % 5 === 0 ? 11 : 6;
      ctx.moveTo(x, -RULER_W / 2); ctx.lineTo(x, -RULER_W / 2 + len); ctx.moveTo(x, RULER_W / 2); ctx.lineTo(x, RULER_W / 2 - len);
    }
    ctx.stroke();
    ctx.textAlign = "center"; ctx.textBaseline = "top";
    for (let i = 0; i <= n; i += 10) ctx.fillText(String(+(i * step).toPrecision(6)), -RULER_LEN / 2 + i * px, -RULER_W / 2 + 18);
    ctx.textAlign = "left"; ctx.fillText(unit, -RULER_LEN / 2 + 6, RULER_W / 2 - 28);
  } else {
    for (let d = 0; d <= 180; d++) {
      const a = (-d * Math.PI) / 180, len = d % 10 === 0 ? 16 : d % 5 === 0 ? 11 : 6;
      ctx.moveTo(Math.cos(a) * PROT_R, Math.sin(a) * PROT_R); ctx.lineTo(Math.cos(a) * (PROT_R - len), Math.sin(a) * (PROT_R - len));
    }
    ctx.moveTo(-8, 0); ctx.lineTo(8, 0); ctx.moveTo(0, -8); ctx.lineTo(0, 0);
    ctx.stroke();
    ctx.textAlign = "center"; ctx.textBaseline = "middle";
    for (let d = 0; d <= 180; d += 10) {
      const a = (-d * Math.PI) / 180;
      ctx.save(); ctx.translate(Math.cos(a) * (PROT_R - 28), Math.sin(a) * (PROT_R - 28)); ctx.rotate(a + Math.PI / 2); ctx.fillText(String(d), 0, 0); ctx.restore();
    }
  }
  const [kx, ky] = knobAt(s); // the knob that turns it
  ctx.beginPath(); ctx.arc(kx, ky, KNOB_R, 0, Math.PI * 2);
  ctx.fillStyle = dark ? "rgba(30,34,44,0.9)" : "rgba(255,255,255,0.92)"; ctx.fill(); ctx.strokeStyle = edge; ctx.stroke();
  ctx.beginPath(); ctx.arc(kx, ky, KNOB_R - 7, -2.4, 1.4); ctx.strokeStyle = ink; ctx.lineWidth = 1.6; ctx.stroke();
  ctx.restore();
  if (readout) paintReadout(ctx, readout.text, readout.x, readout.y, dark);
}

/** A small label beside the pen (screen pixels), as the original shows a length, an angle or a size while drawing. */
export function paintReadout(ctx: CanvasRenderingContext2D, text: string, px: number, py: number, dark: boolean) {
  ctx.save();
  ctx.setLineDash([]); ctx.lineWidth = 1.5;
  ctx.font = "600 13px system-ui, sans-serif";
  const w = ctx.measureText(text).width + 14, x = px + 18, y = py - 34;
  ctx.fillStyle = dark ? "rgba(30,34,44,0.92)" : "rgba(255,255,255,0.95)"; ctx.strokeStyle = dark ? "rgba(125,146,255,0.75)" : "rgba(79,107,255,0.7)";
  ctx.beginPath(); ctx.roundRect(x, y, w, 24, 6); ctx.fill(); ctx.stroke();
  ctx.fillStyle = dark ? "#e8ebf2" : "#1d2230"; ctx.textBaseline = "middle"; ctx.textAlign = "left"; ctx.fillText(text, x + 7, y + 12);
  ctx.restore();
}

/** The marker for what a snap caught (screen pixels), CAD fashion as the original's: a square for an end, a triangle for a
 *  midpoint, a circle for a centre, a diamond for a quadrant point, a cross for an intersection, an hourglass for a point along
 *  an edge, with its word beside it. */
export function paintSnap(ctx: CanvasRenderingContext2D, t: "end" | "mid" | "centre" | "quad" | "int" | "on", word: string, px: number, py: number, dark: boolean) {
  const k = 6, accent = dark ? "#7d92ff" : "#4f6bff";
  ctx.save();
  ctx.setLineDash([]); ctx.strokeStyle = ctx.fillStyle = accent; ctx.lineWidth = 2; ctx.lineCap = ctx.lineJoin = "round";
  ctx.beginPath();
  if (t === "end") ctx.rect(px - k, py - k, k * 2, k * 2);
  else if (t === "mid") { ctx.moveTo(px, py - k * 1.15); ctx.lineTo(px + k * 1.1, py + k * 0.8); ctx.lineTo(px - k * 1.1, py + k * 0.8); ctx.closePath(); }
  else if (t === "centre") { ctx.arc(px, py, k, 0, Math.PI * 2); ctx.moveTo(px + 1.5, py); ctx.arc(px, py, 1.5, 0, Math.PI * 2); }
  else if (t === "quad") { ctx.moveTo(px, py - k * 1.2); ctx.lineTo(px + k * 1.2, py); ctx.lineTo(px, py + k * 1.2); ctx.lineTo(px - k * 1.2, py); ctx.closePath(); }
  else if (t === "on") { ctx.moveTo(px - k, py - k); ctx.lineTo(px + k, py - k); ctx.lineTo(px - k, py + k); ctx.lineTo(px + k, py + k); ctx.closePath(); }
  else { ctx.moveTo(px - k, py - k); ctx.lineTo(px + k, py + k); ctx.moveTo(px + k, py - k); ctx.lineTo(px - k, py + k); }
  ctx.stroke();
  ctx.font = "600 11px system-ui, sans-serif";
  const w = ctx.measureText(word).width + 10, x = px + k + 6, y = py + k + 4;
  ctx.fillStyle = dark ? "rgba(30,34,44,0.92)" : "rgba(255,255,255,0.92)";
  ctx.beginPath(); ctx.roundRect(x, y, w, 17, 5); ctx.fill();
  ctx.fillStyle = accent; ctx.textBaseline = "middle"; ctx.textAlign = "left"; ctx.fillText(word, x + 5, y + 9);
  ctx.restore();
}
