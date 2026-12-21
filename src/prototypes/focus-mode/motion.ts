// The one number a focus runs on: 0 on the board, 1 in focus. A spring with no bounce, so it can be turned round or taken by a finger at any moment.
export interface View { x: number; y: number; z: number }
export interface Box { x: number; y: number; w: number; h: number }
export const mix = (a: number, b: number, t: number) => a + (b - a) * t;
/** Between two views, `at` (a board point) going straight from its place in one to its place in the other while the zoom changes evenly. */
export function between(a: View, b: View, at: { x: number; y: number }, t: number): View {
  const z = a.z * Math.pow(b.z / a.z, t);
  return { z, x: mix(a.x + at.x * a.z, b.x + at.x * b.z, t) - at.x * z, y: mix(a.y + at.y * a.z, b.y + at.y * b.z, t) - at.y * z };
}
export const seen = (b: Box, v: View): Box => ({ x: v.x + b.x * v.z, y: v.y + b.y * v.z, w: b.w * v.z, h: b.h * v.z });
/** `kind` "decay" is the board's glide as it is today: at full speed from the first frame. */
export class Run {
  p = 0; v = 0; goal = 0; seconds = 0.3; kind: "spring" | "decay" | "cut" = "spring";
  step(dt: number): boolean {
    if (this.kind === "cut") { this.p = this.goal; this.v = 0; return false; }
    if (this.kind === "decay") { this.p += (this.goal - this.p) * (1 - Math.exp(-dt / 0.11)); this.v = 0; }
    else { // solved, not stepped, so 60 and 240 frames a second move alike
      const w = 6.6 / this.seconds, d = this.p - this.goal, c = this.v + w * d, e = Math.exp(-w * dt);
      this.p = this.goal + (d + c * dt) * e; this.v = (this.v - w * c * dt) * e;
    }
    if (Math.abs(this.p - this.goal) < 0.0008 && Math.abs(this.v) < 0.02) { this.p = this.goal; this.v = 0; return false; }
    return true;
  }
}
