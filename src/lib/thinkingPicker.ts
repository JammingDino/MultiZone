// The zone editor's single reasoning picker (0.24): one select whose options
// are what the model's detected profile supports. "off" maps to the zone's
// thinkingEnabled=false, "on" to enabled with no level, anything else to
// enabled at that level.

import type { ThinkingEffort, ThinkingProfile } from "./types";

const LADDER = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

/** A reasoning level read from a file: any level on the ladder, else medium. */
export const asEffort = (v: unknown): ThinkingEffort =>
  typeof v === "string" && LADDER.includes(v) ? (v as ThinkingEffort) : "medium";

export const LEVEL_LABELS: Record<string, string> = {
  off: "Off", on: "On", none: "None", minimal: "Minimal", low: "Low", medium: "Medium", high: "High", xhigh: "Extra high", max: "Max",
};

/** The options to offer, or null when the model has no reasoning mode. */
export function pickerOptions(p: Pick<ThinkingProfile, "control" | "levels" | "canDisable">): string[] | null {
  if (p.control === "none") return null;
  const levels = p.levels.length ? p.levels : ["on"];
  return p.canDisable || !p.levels.length ? ["off", ...levels] : levels;
}

/** What the picker shows for a zone's stored switch and level. */
export function pickerValue(enabled: boolean, effort: string, options: string[]): string {
  if (!enabled && options.includes("off")) return "off";
  const levels = options.filter((o) => o !== "off");
  if (levels.includes(effort)) return effort;
  if (levels.length === 1) return levels[0];
  // The nearest rung, a tie going up — what the backend sends.
  const rank = (l: string) => { const i = LADDER.indexOf(l); return i < 0 ? 3 : i; };
  const a = rank(effort);
  return levels.reduce((best, l) => {
    const d = Math.abs(rank(l) - a), bd = Math.abs(rank(best) - a);
    return d < bd || (d === bd && rank(l) > rank(best)) ? l : best;
  });
}

/** The zone fields a pick sets. "on" keeps the stored level. */
export function applyPick(value: string, effort: ThinkingEffort): { enabled: boolean; effort: ThinkingEffort } {
  if (value === "off") return { enabled: false, effort };
  if (value === "on") return { enabled: true, effort };
  return { enabled: true, effort: value as ThinkingEffort };
}
