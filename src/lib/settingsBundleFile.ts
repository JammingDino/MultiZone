/**
 * The settings-export file format: its kind, version, the keys that never travel,
 * and the parser. Kept free of app imports so the parser is testable on its own.
 */
import type { AppSettings } from "./types";
import type { SettingsBundle } from "./settingsBundle";
import type { ThemePrefs } from "@/store/app";

export const BUNDLE_KIND = "multizone.settings";
/** v2 added `memories`, `providerNames` and per-section export selection. */
export const BUNDLE_VERSION = 2;

/**
 * Parse and validate a bundle file. Throws with a readable message rather than
 * letting a wrong file (a zone export, say) half-apply.
 */
export function parseSettingsBundle(raw: string): SettingsBundle {
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    throw new Error("That file isn't valid JSON.");
  }
  if (!parsed || typeof parsed !== "object") throw new Error("That file isn't a settings export.");
  const b = parsed as Partial<SettingsBundle>;
  if (b.kind !== BUNDLE_KIND) {
    throw new Error("That file isn't a MultiZone settings export.");
  }
  if (typeof b.version !== "number" || b.version > BUNDLE_VERSION) {
    throw new Error(
      `That export was written by a newer MultiZone (format v${b.version}). Update this install first.`,
    );
  }
  return {
    kind: BUNDLE_KIND,
    version: b.version,
    exportedAt: typeof b.exportedAt === "string" ? b.exportedAt : "",
    appVersion: typeof b.appVersion === "string" ? b.appVersion : undefined,
    includesSecrets: b.includesSecrets === true,
    // Machine-local keys and an old file's defaults are dropped by the backend, which the plan reports.
    appSettings: b.appSettings && typeof b.appSettings === "object" && !Array.isArray(b.appSettings) ? b.appSettings : {},
    theme: (b.theme ?? {}) as Partial<ThemePrefs>,
    providers: Array.isArray(b.providers) ? b.providers : [],
    // A file written before migration 074 has no libraryEntryId on any zone: those zones match the
    // library by name, as 075 marks the ones that were already here ("by-name"). null is a 074+ hand-made zone.
    zones: Array.isArray(b.zones)
      ? b.zones.map((z) => (z && typeof z === "object" && !("libraryEntryId" in z) ? { ...z, libraryEntryId: "by-name" } : z))
      : [],
    skills: Array.isArray(b.skills) ? b.skills : [],
    mcpServers: Array.isArray(b.mcpServers) ? b.mcpServers : [],
    // v1 files predate both of these.
    memories: Array.isArray(b.memories) ? b.memories : [],
    providerNames: b.providerNames && typeof b.providerNames === "object" ? b.providerNames : {},
  };
}

const LEVELS = ["none", "safe", "safe_moderate", "all"];
const LEVEL_WORDS: Record<string, string> = {
  none: "ask about every tool",
  safe: "approve safe tools only",
  safe_moderate: "approve safe and moderate tools",
  all: "approve every tool",
};

type Rules = Partial<AppSettings["approvals"]>;

/** What going from one set of approval rules to another lets run without asking, a sentence each. */
function looserRules(inc: Rules, cur: Rules): string[] {
  const out: string[] = [];
  const incCats = inc.categories ?? {};
  const curCats = cur.categories ?? {};
  for (const [cat, v] of Object.entries(incCats)) {
    if (v === true && curCats[cat as keyof typeof curCats] !== true) out.push(`Runs ${cat} tools without asking.`);
  }
  for (const [cat, v] of Object.entries(curCats)) {
    if (v === false && !(cat in incCats)) out.push(`Stops always asking about ${cat} tools.`);
  }
  const added = (to?: string[], from?: string[]) => (to ?? []).filter((x) => !(from ?? []).includes(x));
  const list = (xs: string[]) => xs.map((x) => `\`${x}\``).join(", ");
  const allow = added(inc.shellAllow, cur.shellAllow);
  if (allow.length) out.push(`Runs these commands without asking: ${list(allow)}.`);
  const unDenied = added(cur.shellDeny, inc.shellDeny);
  if (unDenied.length) out.push(`Stops refusing these commands: ${list(unDenied)}.`);
  const editAllow = added(inc.editAllow, cur.editAllow);
  if (editAllow.length) out.push(`Edits these paths without asking: ${list(editAllow)}.`);
  const editUnDenied = added(cur.editDeny, inc.editDeny);
  if (editUnDenied.length) out.push(`Stops refusing edits in: ${list(editUnDenied)}.`);
  if (inc.planEntry === "auto" && cur.planEntry !== "auto") out.push(PLANS);
  if (inc.competeAutoPick === true && cur.competeAutoPick !== true) out.push(PICKS);
  return out;
}

const PLANS = "Lets the model start plan mode without asking.";
const PICKS = "Applies a competition's winner without asking.";

/** How many runs a sandbox mode fences: none, the unattended ones, all (`sandbox::decide`). */
const fence = (mode: unknown) => (mode === "always" ? 2 : mode === "off" ? 0 : 1);
const SANDBOX_WORDS = ["Turns the shell sandbox off", "Uses the shell sandbox for unattended runs only"];

interface ZoneRules { approvals?: string | null; toolConfig?: string | null }

/**
 * What an import would change about what runs without asking or outside the sandbox, in plain words,
 * compared with this install's settings now. (Who can reach the app is this
 * machine's: the API settings never import.) `zones` are the ones the import would write, `here` the zone each replaces.
 * The import still takes all of it (the user's call, 30 Nov); this is so the
 * dialog can say so first.
 */
export function riskyImportChanges(
  incoming: Partial<AppSettings>,
  current: Partial<AppSettings>,
  zones: (ZoneRules & { name: string; here?: ZoneRules })[] = [],
): { approvals: string[] } {
  const has = (k: keyof AppSettings) => k in incoming;

  const approvals: string[] = [];
  if (has("autoApproveLevel")) {
    const to = incoming.autoApproveLevel ?? "";
    const from = current.autoApproveLevel ?? "all";
    if (LEVELS.indexOf(to) > LEVELS.indexOf(from)) {
      approvals.push(`Tools: ${LEVEL_WORDS[to] ?? to} (now: ${LEVEL_WORDS[from] ?? from}).`);
    }
  }
  if (has("approvals")) approvals.push(...looserRules(incoming.approvals ?? {}, current.approvals ?? {}));
  if (has("protectGit") && incoming.protectGit === false && current.protectGit !== false) {
    approvals.push("Lets edits change files inside .git folders.");
  }
  if (has("planEntry") && incoming.planEntry === "auto" && current.planEntry !== "auto") approvals.push(PLANS);
  if (has("competeAutoPick") && incoming.competeAutoPick === true && current.competeAutoPick !== true) approvals.push(PICKS);
  if (has("shellSandbox") && fence(incoming.shellSandbox) < fence(current.shellSandbox)) {
    approvals.push(`${SANDBOX_WORDS[fence(incoming.shellSandbox)]}.`);
  }
  if (has("mcpCommandReview") && incoming.mcpCommandReview === "claude" && current.mcpCommandReview !== "claude") {
    approvals.push("Lets Claude approve new MCP commands, instead of you.");
  }
  for (const z of zones) {
    const rules = (r?: ZoneRules) => (jsonObject(r?.approvals) ?? {}) as Rules;
    const lines = looserRules(rules(z), rules(z.here));
    const mode = (r?: ZoneRules) => fence(jsonObject(r?.toolConfig)?.shell_sandbox ?? current.shellSandbox);
    if (mode(z) < mode(z.here)) lines.push(`${SANDBOX_WORDS[mode(z)]}.`);
    approvals.push(...lines.map((l) => `Zone “${z.name}”: ${l[0].toLowerCase()}${l.slice(1)}`));
  }
  return { approvals };
}

function jsonObject(json: string | null | undefined): Record<string, unknown> | null {
  try {
    const o = JSON.parse(json ?? "");
    return o && typeof o === "object" && !Array.isArray(o) ? o : null;
  } catch {
    return null;
  }
}

/**
 * An MCP server's env or headers for a file without secrets: the names stay, so
 * the other machine knows what to fill in, and every value is blanked.
 */
export function blankValues(json: string | null): string | null {
  const o = jsonObject(json);
  return o ? JSON.stringify(Object.fromEntries(Object.keys(o).map((k) => [k, ""]))) : null;
}

/**
 * Importing a file without secrets over a row this install already has: each
 * blanked value takes this install's own, so the import doesn't wipe a token.
 */
export function keepLocalValues(incoming: string | null, local: string | null | undefined): string | null {
  const inc = jsonObject(incoming);
  const loc = jsonObject(local);
  if (!inc || !loc) return incoming;
  for (const [k, v] of Object.entries(inc)) if (v === "" && typeof loc[k] === "string") inc[k] = loc[k];
  return JSON.stringify(inc);
}
