import type { Box, View } from "@/lib/board";

/** Colours read from the page's theme once, not every frame. */
export interface Theme { accent: string; bg: string; ink: string }

/**
 * The selection: a soft wash of the accent inside a rounded outline, round handles that lift off the board, and the turn
 * handle on its stalk. In screen px on whole device pixels, so it is crisp at any zoom; `k` is the controls' size, `coarse`
 * a pen or finger. Only the look: where each handle is (and so what a press there takes) is as before.
 */
export function paintSelection(ctx: CanvasRenderingContext2D, dpr: number, v: View, b: Box, k: number, coarse: boolean, th: Theme) {
  const px = (n: number) => Math.round(n * dpr) / dpr, hair = Math.max(1, Math.round(dpr * k)) / dpr, o = hair / 2;
  const pad = 5 * k, x0 = px(b[0] * v.z + v.x - pad) + o, y0 = px(b[1] * v.z + v.y - pad) + o, x1 = px(b[2] * v.z + v.x + pad) + o, y1 = px(b[3] * v.z + v.y + pad) + o;
  const mx = px((x0 + x1) / 2) + o, my = px((y0 + y1) / 2) + o, s = px((coarse ? 13 : 8) * k), round = Math.min(6 * k, (x1 - x0) / 4, (y1 - y0) / 4);
  const lift = (x: number, y: number, r: number) => { ctx.globalAlpha = 0.2; ctx.fillStyle = "#000"; ctx.beginPath(); ctx.arc(x, y + 0.8 * k, r + 0.9 * k, 0, Math.PI * 2); ctx.fill(); ctx.globalAlpha = 1; }; // a shadow without a blur, so it costs nothing a frame
  ctx.save();
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.setLineDash([]);
  ctx.beginPath(); ctx.roundRect(x0, y0, x1 - x0, y1 - y0, round);
  ctx.fillStyle = th.accent; ctx.globalAlpha = 0.06; ctx.fill(); ctx.globalAlpha = 1;
  ctx.lineWidth = Math.max(1, Math.round(1.5 * dpr * k)) / dpr;
  ctx.strokeStyle = th.accent;
  ctx.stroke();
  // the turn handle: an accent disc with a white arrow curling round
  const r = (coarse ? 13 : 10) * k, ty = b[1] * v.z + v.y - (coarse ? 40 : 30) * k, tx = mx;
  ctx.lineWidth = hair;
  ctx.beginPath(); ctx.moveTo(mx, y0); ctx.lineTo(mx, ty + r); ctx.stroke();
  lift(tx, ty, r);
  ctx.beginPath(); ctx.arc(tx, ty, r, 0, Math.PI * 2); ctx.fillStyle = th.accent; ctx.fill();
  const ar = r * 0.52, a1 = Math.PI * 0.45, ex = tx + Math.cos(a1) * ar, ey = ty + Math.sin(a1) * ar, hd = r * 0.42, sn = Math.sin(a1), cs = Math.cos(a1);
  ctx.strokeStyle = ctx.fillStyle = "#fff"; ctx.lineWidth = Math.max(1.6, r * 0.17); ctx.lineCap = "round";
  ctx.beginPath(); ctx.arc(tx, ty, ar, -Math.PI * 0.95, a1); ctx.stroke();
  ctx.beginPath(); ctx.moveTo(ex - sn * hd * 0.9, ey + cs * hd * 0.9); ctx.lineTo(ex + cs * hd * 0.75, ey + sn * hd * 0.75); ctx.lineTo(ex - cs * hd * 0.75, ey - sn * hd * 0.75); ctx.closePath(); ctx.fill();
  const hr = s * 0.62, roomX = x1 - x0 > s * 3.2, roomY = y1 - y0 > s * 3.2; // on something small, the side handles would hide it
  ctx.lineWidth = Math.max(1, Math.round(1.5 * dpr * k)) / dpr;
  for (const [x, y, on] of [[x0, y0, true], [x1, y0, true], [x1, y1, true], [x0, y1, true], [mx, y0, roomX], [x1, my, roomY], [mx, y1, roomX], [x0, my, roomY]] as const) {
    if (!on) continue;
    lift(x, y, hr);
    ctx.beginPath(); ctx.arc(x, y, hr, 0, Math.PI * 2); ctx.fillStyle = "#fff"; ctx.fill(); ctx.strokeStyle = th.accent; ctx.stroke();
  }
  ctx.restore();
}
