/**
 * The closed "More options" line of the zone editor (BM 7 follow-up): it names
 * what is set inside, so a non-default value never hides behind the fold. It
 * reads the same tool-config JSON the controls write, and a config that isn't
 * valid JSON (mid-edit in the raw box) is reported, never thrown.
 */
import type { ApprovalPolicy } from "@/lib/types";

/** Tool-config keys the editor's own controls own; anything else came from the raw box or the API. */
const KNOWN_KEYS = new Set(["research", "agents", "read_only", "prompt_sections", "tool_descriptions", "tts_voice"]);

const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;

/** "2 overrides · 1 rule", or null when the zone follows Settings → Approvals entirely. */
export function approvalsSummary(p: ApprovalPolicy): string | null {
  const overrides = Object.keys(p.categories).length + (p.planEntry ? 1 : 0);
  const rules = p.shellAllow.length + p.shellDeny.length + p.editAllow.length + p.editDeny.length;
  const parts = [overrides && plural(overrides, "override"), rules && plural(rules, "rule")].filter(Boolean);
  return parts.length ? parts.join(" · ") : null;
}

export function moreOptionsSummary(o: {
  fallbackName: string | null;
  ttsVoice: string;
  approvals: ApprovalPolicy;
  /** How many of Images / Audio / Video are pinned for this zone's model. */
  inputsSet: number;
  toolConfig: string;
}): string {
  const parts: string[] = [];
  if (o.fallbackName) parts.push(`Backup: ${o.fallbackName}`);
  if (o.ttsVoice.trim()) parts.push(`Voice: ${o.ttsVoice.trim()}`);
  const ap = approvalsSummary(o.approvals);
  if (ap) parts.push(`Approvals: ${ap}`);
  if (o.inputsSet) parts.push(`${plural(o.inputsSet, "input")} set`);
  let cfg: unknown = null;
  try {
    cfg = JSON.parse(o.toolConfig || "{}");
  } catch {
    parts.push("Raw tool config isn't valid JSON");
  }
  if (cfg && typeof cfg === "object") {
    const c = cfg as Record<string, unknown>;
    if (c.prompt_sections && typeof c.prompt_sections === "object" && Object.keys(c.prompt_sections).length) {
      parts.push("Request size trimmed");
    }
    if (Object.keys(c).some((k) => !KNOWN_KEYS.has(k))) parts.push("Custom tool config");
  }
  return parts.length ? parts.join(" · ") : "backup zone, voice, approvals, inputs, request size: all default";
}
