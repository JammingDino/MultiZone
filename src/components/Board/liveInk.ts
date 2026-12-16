import type { Box, View } from "@/lib/board";
import type { BoardStroke } from "@/lib/types";
import { chisel, centre, THIN_PX } from "./paint";
import { strokeOutline } from "./strokePath";

const PIECE = 16; // samples to a box

/**
 * The line under the pen, on a canvas of its own over the board, shown only while a line is on it. Not `desynchronized`:
 * on Windows the browser may give such a canvas a screen layer of its own, which can hide the board under it in black.
 * Only the part that changed since the last time is painted: the new samples, and the tip, which runs on to where the pen
 * is and is drawn again each time. The rest of the board is not touched while the pen is down.
 */
export class LiveInk {
  private g: CanvasRenderingContext2D;
  private of: BoardStroke | null = null;
  private view: View = { x: 0, y: 0, z: 0 };
  private done = 0; // samples laid for good
  private tip: Box | null = null; // device px, what was provisional last time
  private boxes: Box[] = []; // board units, by PIECE
  /** Frames left before the line goes: it stays until the board has been seen with it on. */
  left = 0;

  constructor(private cv: HTMLCanvasElement) { this.g = cv.getContext("2d")!; this.show(false); }
  private show(on: boolean) { this.cv.style.visibility = on ? "" : "hidden"; }
  get busy() { return !!this.of; }
  size(w: number, h: number) { this.clear(); if (this.cv.width !== w || this.cv.height !== h) { this.cv.width = w; this.cv.height = h; } }
  clear() {
    if (!this.of) return;
    this.of = this.tip = null;
    this.g.setTransform(1, 0, 0, 1, 0, 0);
    this.g.clearRect(0, 0, this.cv.width, this.cv.height);
    this.show(false);
  }

  /** `s` as it is now; `ahead`: the samples from its end to the pen's point, which may all be different next time. */
  paint(s: BoardStroke, ahead: number[], v: View, dpr: number, ink: string) {
    const { g } = this, r = v.z * dpr, kept = s.p.length / 3, p = ahead.length ? [...s.p, ...ahead] : s.p, n = p.length / 3;
    if (!n) return;
    if (this.of !== s || v.x !== this.view.x || v.y !== this.view.y || v.z !== this.view.z) {
      this.clear();
      Object.assign(this, { of: s, view: v, done: 0, boxes: [], tip: null });
      this.show(true);
    }
    this.left = 0;
    const m = s.w * 2 + 2 / r; // past a sample's own point: the widest nib, chisel included
    const boxFrom = (a: number, b: number): Box => {
      const o: Box = [Infinity, Infinity, -Infinity, -Infinity];
      for (let i = Math.max(0, a); i < b; i++) { const x = p[i * 3], y = p[i * 3 + 1]; o[0] = Math.min(o[0], x - m); o[1] = Math.min(o[1], y - m); o[2] = Math.max(o[2], x + m); o[3] = Math.max(o[3], y + m); }
      return o;
    };
    const X = Math.round(v.x * dpr), Y = Math.round(v.y * dpr);
    const px = (b: Box): Box => [Math.max(0, Math.floor(b[0] * r + X)), Math.max(0, Math.floor(b[1] * r + Y)), Math.min(this.cv.width, Math.ceil(b[2] * r + X)), Math.min(this.cv.height, Math.ceil(b[3] * r + Y))];
    const fresh = px(boxFrom(this.done - 1, n)), t = this.tip;
    const d: Box = t ? [Math.min(t[0], fresh[0]), Math.min(t[1], fresh[1]), Math.max(t[2], fresh[2]), Math.max(t[3], fresh[3])] : fresh;
    this.done = Math.max(0, kept - 3);
    this.tip = px(boxFrom(this.done - 1, n));
    for (let i = this.boxes.length * PIECE; i + PIECE <= this.done; i += PIECE) this.boxes.push(boxFrom(i - 1, i + PIECE + 1));
    if (d[2] <= d[0] || d[3] <= d[1]) return;
    const b: Box = [(d[0] - X) / r, (d[1] - Y) / r, (d[2] - X) / r, (d[3] - Y) / r];
    const path = new Path2D(), thin = s.w * r < THIN_PX, some = thin || s.nib === "chisel";
    if (some) { if (thin) centre(path, p); else chisel(path, p, s.w); } // shortcut: these two go over the whole line each time (clipped); piece by piece if a very long one lags
    else {
      let from = -1;
      for (let i = 0; i < this.boxes.length; i++) {
        const q = this.boxes[i], on = q[0] <= b[2] && q[2] >= b[0] && q[1] <= b[3] && q[3] >= b[1];
        if (on && from < 0) from = i * PIECE;
        else if (!on && from >= 0) { strokeOutline(path, p, s.w, { live: true, from, to: i * PIECE }); from = -1; }
      }
      strokeOutline(path, p, s.w, { live: true, from: from < 0 ? this.boxes.length * PIECE : from });
    }
    g.setTransform(1, 0, 0, 1, 0, 0);
    g.save();
    g.beginPath();
    g.rect(d[0], d[1], d[2] - d[0], d[3] - d[1]);
    g.clip();
    g.clearRect(d[0], d[1], d[2] - d[0], d[3] - d[1]);
    g.setTransform(r, 0, 0, r, X, Y);
    g.lineCap = g.lineJoin = "round";
    g.strokeStyle = g.fillStyle = s.c === "ink" ? ink : s.c;
    if (thin) { g.lineWidth = Math.max(s.w, 0.9 / r); g.stroke(path); } else g.fill(path);
    g.restore();
  }
}
