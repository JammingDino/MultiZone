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
 * install has already done for itself, and the API token is a local secret that
 * should be regenerated per machine.
 */
export const LOCAL_ONLY_SETTINGS = [
  "defaultDirectory",      // filesystem path — each install defaults it to Downloads
  "markdownMirrorDir",     // filesystem path
  "sttInputDevice",        // a microphone that exists on this machine
  "apiToken",              // local secret; regenerate on the other machine
  "seededStarterZones",    // one-time seeding bookkeeping
  "seededLibrary",
  "seededSkills",
  "seededSkillsVersion",
  "libraryCuratedVersion",
  "onboardingSkipped",     // this install's own first-run state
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
    zones: Array.isArray(b.zones) ? b.zones : [],
    skills: Array.isArray(b.skills) ? b.skills : [],
    mcpServers: Array.isArray(b.mcpServers) ? b.mcpServers : [],
    // v1 files predate both of these.
    memories: Array.isArray(b.memories) ? b.memories : [],
    providerNames: b.providerNames && typeof b.providerNames === "object" ? b.providerNames : {},
  };
}
