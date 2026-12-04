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
 * App-settings keys deliberately dropped on export. Paths are machine-local and
 * may not even exist on the other side, the seeding flags describe what *this*
 * install has already done for itself. The API token travels (the user's call,
 * 30 Nov: an import brings all of someone's settings); both dialogs say so.
 */
export const LOCAL_ONLY_SETTINGS = [
  "defaultDirectory",      // filesystem path — each install defaults it to Downloads
  "markdownMirrorDir",     // filesystem path
  "sttInputDevice",        // a microphone that exists on this machine
  "seededStarterZones",    // one-time seeding bookkeeping
  "seededLibrary",
  "seededSkills",
  "seededSkillsVersion",
  "libraryCuratedVersion",
  "onboardingSkipped",     // this install's own first-run state
  "onboardingStarted",
  "updateCheckOnLaunch",   // whether this install phones home for updates
] as const satisfies readonly (keyof AppSettings)[];

/** The settings blob without this install's own keys — what an export writes and all an import takes. */
export function withoutLocalSettings(settings: unknown): Partial<AppSettings> {
  if (!settings || typeof settings !== "object" || Array.isArray(settings)) return {};
  const out: Record<string, unknown> = { ...settings };
  for (const k of LOCAL_ONLY_SETTINGS) delete out[k];
  return out as Partial<AppSettings>;
}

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
    appSettings: withoutLocalSettings(b.appSettings),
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

/** The API settings an import can change; applied to the running server as soon as it lands. */
export const API_SETTINGS = ["apiEnabled", "apiPort", "apiToken", "apiLan", "apiBindAddress", "apiDiscovery"] as const;

/** Whether an import's preferences change any of `API_SETTINGS`. */
export function changesApi(incoming: Partial<AppSettings>, current: Partial<AppSettings>): boolean {
  return API_SETTINGS.some((k) => k in incoming && incoming[k] !== current[k]);
}

const LEVELS = ["none", "safe", "safe_moderate", "all"];
const LEVEL_WORDS: Record<string, string> = {
  none: "ask about every tool",
  safe: "approve safe tools only",
  safe_moderate: "approve safe and moderate tools",
  all: "approve every tool",
};

/**
 * What an import would change about who can reach the app and what runs
 * without asking, in plain words, compared with this install's settings now.
 * The import still takes all of it (the user's call, 30 Nov); this is so the
 * dialog can say so first.
 */
export function riskyImportChanges(
  incoming: Partial<AppSettings>,
  current: Partial<AppSettings>,
): { network: string[]; approvals: string[] } {
  const network: string[] = [];
  const has = (k: keyof AppSettings) => k in incoming;
  if (has("apiEnabled") && incoming.apiEnabled && !current.apiEnabled) network.push("Turns on the app's API.");
  if (has("apiLan") && incoming.apiLan && !current.apiLan) {
    network.push("Puts the API on your network, so other devices can try to reach it.");
  }
  const lan = has("apiLan") ? incoming.apiLan : current.apiLan;
  if (lan && has("apiBindAddress") && incoming.apiBindAddress && incoming.apiBindAddress !== current.apiBindAddress) {
    network.push(`Listens on ${incoming.apiBindAddress} (now: ${current.apiBindAddress || "picked automatically"}).`);
  }
  if (has("apiDiscovery") && incoming.apiDiscovery && !current.apiDiscovery) {
    network.push("Announces the app on your network so devices can find it.");
  }

  const approvals: string[] = [];
  if (has("autoApproveLevel")) {
    const to = incoming.autoApproveLevel ?? "";
    const from = current.autoApproveLevel ?? "all";
    if (LEVELS.indexOf(to) > LEVELS.indexOf(from)) {
      approvals.push(`Tools: ${LEVEL_WORDS[to] ?? to} (now: ${LEVEL_WORDS[from] ?? from}).`);
    }
  }
  if (has("approvals")) {
    const inc = incoming.approvals ?? ({} as NonNullable<AppSettings["approvals"]>);
    const cur = current.approvals ?? ({} as NonNullable<AppSettings["approvals"]>);
    const incCats = inc.categories ?? {};
    const curCats = cur.categories ?? {};
    for (const [cat, v] of Object.entries(incCats)) {
      if (v === true && curCats[cat as keyof typeof curCats] !== true) approvals.push(`Runs ${cat} tools without asking.`);
    }
    for (const [cat, v] of Object.entries(curCats)) {
      if (v === false && !(cat in incCats)) approvals.push(`Stops always asking about ${cat} tools.`);
    }
    const added = (to?: string[], from?: string[]) => (to ?? []).filter((x) => !(from ?? []).includes(x));
    const list = (xs: string[]) => xs.map((x) => `\`${x}\``).join(", ");
    const allow = added(inc.shellAllow, cur.shellAllow);
    if (allow.length) approvals.push(`Runs these commands without asking: ${list(allow)}.`);
    const unDenied = added(cur.shellDeny, inc.shellDeny);
    if (unDenied.length) approvals.push(`Stops refusing these commands: ${list(unDenied)}.`);
    const editAllow = added(inc.editAllow, cur.editAllow);
    if (editAllow.length) approvals.push(`Edits these paths without asking: ${list(editAllow)}.`);
    const editUnDenied = added(cur.editDeny, inc.editDeny);
    if (editUnDenied.length) approvals.push(`Stops refusing edits in: ${list(editUnDenied)}.`);
  }
  if (has("protectGit") && incoming.protectGit === false && current.protectGit !== false) {
    approvals.push("Lets edits change files inside .git folders.");
  }
  if (has("planEntry") && incoming.planEntry === "auto" && current.planEntry !== "auto") {
    approvals.push("Lets the model start plan mode without asking.");
  }
  return { network, approvals };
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
