/** Two rules of the zone editor, kept apart so `scripts/zone-edit.test.mjs` can run them. No imports but types. */
import type { ToolFunctionInfo } from "./types";

/**
 * How much of a tool a read-only zone's model gets: all its functions, those that only read, or none. MCP tools the user
 * ticks still apply. With nothing said by the computer (an older one), the Read-only preset's own list stands in.
 */
export function readOnlyAccess(id: string, fns: ToolFunctionInfo[], inPreset: (id: string) => boolean): "all" | "some" | "none" {
  if (id.startsWith("mcp__")) return "all";
  const mine = fns.filter((f) => f.toolId === id);
  if (!mine.length || mine.some((f) => f.readOk === undefined)) return inPreset(id) ? "all" : "none";
  const ok = mine.filter((f) => f.readOk).length;
  return ok === mine.length ? "all" : ok ? "some" : "none";
}

/**
 * The model box after another provider is picked (null: follow the chat). A name belongs to the provider it was picked for:
 * one already named for `to` on this visit comes back; else it starts empty, and `carry` goes in if `to` lists it too.
 */
export function modelOnProvider(held: Record<string, string>, from: string | null, to: string | null, model: string) {
  held[from ?? ""] = model;
  return { model: to ? held[to] ?? "" : "", carry: to && held[to] === undefined ? model.trim() : "" };
}
