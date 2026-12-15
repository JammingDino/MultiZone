import type { View } from "./board.ts";

const TAU = 45; // ms: a wheel notch has all but landed in a tenth of a second
const COAST = 220; // ms: how fast a flicked board comes to rest
const SLOWEST = 0.03; // px a ms

/**
 * Where a board is looked at from. Setting `current` moves it at once and ends any glide, so a finger or a trackpad is
 * always followed exactly; `glide` and `fling` move it over the next frames (`step`, once a frame).
 */
export class Camera {
  /** Reduced motion: everything lands at once. */
  calm = false;
  private v: View = { x: 0, y: 0, z: 1 };
  private goal: View | null = null;
  private tau = TAU;
  private vel: [number, number] | null = null;
  private last = 0;

  get current() { return this.v; }
  set current(v: View) { this.v = v; this.goal = this.vel = null; }
  /** Where it will come to rest: what the next wheel notch adds to, and the zoom worth painting sharp. */
  get end(): View { return this.goal ?? this.v; }
  get gliding() { return !!this.goal; }

  glide(to: View, tau = TAU) {
    if (this.calm) { this.current = to; return; }
    if (!this.goal && !this.vel) this.last = 0;
    this.goal = to;
    this.tau = tau;
    this.vel = null;
  }
  /** Let go while moving, at this many px a ms. */
  fling(x: number, y: number) {
    if (this.calm || Math.hypot(x, y) < 0.15) return;
    this.goal = null;
    this.vel = [x, y];
    this.last = 0;
  }
  /** One frame on; true while there is more to come. */
  step(now: number): boolean {
    if (!this.goal && !this.vel) return false;
    const dt = this.last ? Math.min(50, Math.max(0, now - this.last)) : 8;
    this.last = now;
    if (this.vel) {
      const keep = Math.exp(-dt / COAST), far = COAST * (1 - keep), [x, y] = this.vel;
      this.v = { ...this.v, x: this.v.x + x * far, y: this.v.y + y * far };
      this.vel = Math.hypot(x, y) * keep < SLOWEST ? null : [x * keep, y * keep];
      return !!this.vel;
    }
    const a = this.v, b = this.goal!, k = 1 - Math.exp(-dt / this.tau), turn = Math.log(b.z / a.z);
    if (Math.abs(turn) < 2e-4 && Math.hypot(b.x - a.x, b.y - a.y) < 0.4) { this.v = b; this.goal = null; return false; }
    // The board point at the screen's corner moves in step with 1 / zoom, which keeps whatever the zoom is about exactly where it is.
    const z = a.z * Math.exp(turn * k), u = Math.abs(turn) < 1e-6 ? k : (1 / z - 1 / a.z) / (1 / b.z - 1 / a.z);
    const px = a.x / a.z, py = a.y / a.z;
    this.v = { z, x: (px + (b.x / b.z - px) * u) * z, y: (py + (b.y / b.z - py) * u) * z };
    return true;
  }
}

/** A wheel turned by notches (a mouse), not a trackpad's or a free wheel's stream of small moves. */
export const notched = (e: { deltaMode: number; wheelDeltaY?: number; wheelDeltaX?: number }) => {
  const d = Math.abs(e.wheelDeltaY || e.wheelDeltaX || 0);
  return e.deltaMode === 1 || (d >= 120 && d % 120 === 0);
};
