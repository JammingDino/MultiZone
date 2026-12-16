import type { BoardPen } from "./types.ts";

// Pen setups: saved pens (tool, colour, width, and how the line is steadied) to switch between from the toolbar, the right-click menu or Alt+1…8.

export const MAX_PENS = 8;
const num = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v);

/** The setups in `v` that make sense, at most eight; what is stored may have been written by hand or over the API. */
export function cleanPens(v: unknown): BoardPen[] {
  if (!Array.isArray(v)) return [];
  const out: BoardPen[] = [];
  for (const p of v) {
    if (!p || typeof p !== "object" || (p.tool !== "pen" && p.tool !== "highlighter") || typeof p.colour !== "string" || !p.colour) continue;
    out.push({
      id: typeof p.id === "string" && p.id ? p.id : `p${out.length}`,
      name: typeof p.name === "string" && p.name.trim() ? p.name.trim().slice(0, 40) : `Pen ${out.length + 1}`,
      tool: p.tool, colour: p.colour.slice(0, 40), size: [0, 2, 3, 4].includes(p.size) ? p.size : 1,
      ...(p.nib === "chisel" || p.nib === "round" ? { nib: p.nib } : {}),
      ...(typeof p.pressure === "boolean" ? { pressure: p.pressure } : num(p.pressure) ? { pressure: Math.min(0.95, Math.max(0, p.pressure)) } : {}),
      ...(num(p.opacity) ? { opacity: Math.min(1, Math.max(0.1, p.opacity)) } : {}),
      ...(num(p.smoothing) ? { smoothing: Math.min(1, Math.max(0, p.smoothing)) } : {}),
      ...(num(p.holdMs) ? { holdMs: Math.min(1500, Math.max(0, p.holdMs)) } : {}),
    });
    if (out.length === MAX_PENS) break;
  }
  return out;
}

/** Whether the pen in hand is this setup (tool, colour and width). */
export const isPen = (p: BoardPen, tool: string, colour: string, size: number) => p.tool === tool && p.colour === colour && p.size === size;

/** `pens` with this one added (a new id), or replaced when its id is there; the oldest goes when full. */
export function savePen(pens: BoardPen[], pen: Omit<BoardPen, "id"> & { id?: string }): BoardPen[] {
  const id = pen.id ?? `p${Date.now().toString(36)}${Math.random().toString(36).slice(2, 4)}`;
  const next = { ...pen, id } as BoardPen;
  return pens.some((p) => p.id === id) ? pens.map((p) => (p.id === id ? next : p)) : [...pens, next].slice(-MAX_PENS);
}
