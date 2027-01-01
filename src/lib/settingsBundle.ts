/**
 * Settings export / import (0.9.9, reworked for 1.0).
 *
 * One JSON file that carries a MultiZone setup — providers, zones, skills, MCP
 * servers, global memories, preferences and theme — so a second machine can be
 * brought up to match without re-entering any of it by hand.
 *
 * Three rules shape what goes in and how it lands:
 *
 * - **Nothing is silently duplicated.** A row matching an existing one *by id*
 *   is an update (re-importing the same bundle edits in place). A row matching
 *   an existing one *by name* is skipped — the local copy wins, because a
 *   second provider called "OpenAI" is never what anyone wanted.
 * - **References are rewritten, not trusted.** Skipping a same-named provider
 *   would leave every imported zone pointing at a provider id this install has
 *   never heard of — a zone with a model but no provider, which fails at send
 *   time with nothing to explain it. `planSettingsImport` builds an id map and
 *   `applySettingsBundle` rewrites `providerId`, `baseZoneId` and every provider
 *   setting (`PROVIDER_SETTINGS` in settings_bundle.rs) through it.
 * - **Machine-local values are left out.** Filesystem paths, the API's settings
 *   (on/off, token, port, address), `openIn` and `restoreWindow` belong to this
 *   machine, so the importing install keeps its own. The list is
 *   `LOCAL_ONLY_SETTINGS` in commands/settings_bundle.rs; the plan names the ones a file carried.
 *
 * Every section is opt-in on export (`ExportSelection`) — sharing a couple of
 * providers with a colleague shouldn't also push your theme and your memories
 * at them.
 *
 * Chats, messages, projects and tags are *not* settings and are never included
 * — the markdown mirror in Settings → Data is the tool for content.
 */
import type { AppSettings, Memory, Provider, Skill, Zone } from "./types";
import type { ThemePrefs } from "@/store/app";
import * as api from "./tauri";
import type { ItemText } from "./itemTexts";
import type { BUNDLE_KIND } from "./settingsBundleFile";

export { BUNDLE_KIND, BUNDLE_VERSION, parseSettingsBundle } from "./settingsBundleFile";

/** A provider as exported. `apiKey` is null when keys were excluded. */
export type BundleProvider = Pick<Provider, "id" | "name" | "baseUrl" | "apiKey" | "defaultModel">;
export type BundleZone = Omit<Zone, "createdAt" | "updatedAt">;
export type BundleSkill = Pick<Skill, "id" | "name" | "description" | "content" | "enabled">;
/** Only global memories travel — project/chat-scoped ones point at content that isn't in the bundle. */
export type BundleMemory = Pick<Memory, "id" | "content"> & Partial<Pick<Memory, "updatedAt">>;
export interface BundleMcpServer {
  id: string;
  name: string;
  transport: string;
  command: string | null;
  url: string | null;
  env: string | null;
  /** Travels with the server: a remote connector without its headers is a row that cannot connect. */
  headers: string | null;
  catalogId: string | null;
  enabled: boolean;
}

export interface SettingsBundle {
  kind: typeof BUNDLE_KIND;
  version: number;
  exportedAt: string;
  /** The MultiZone version that wrote the file — informational. */
  appVersion?: string;
  /** True when provider API keys were included. */
  includesSecrets: boolean;
  appSettings: Partial<AppSettings>;
  theme: Partial<ThemePrefs>;
  providers: BundleProvider[];
  zones: BundleZone[];
  skills: BundleSkill[];
  mcpServers: BundleMcpServer[];
  memories: BundleMemory[];
  /**
   * Provider id → name for *every* provider referenced by the exported zones and
   * settings, including providers the user chose not to export. Lets the import
   * side resolve a reference by name instead of dropping it on the floor.
   */
  providerNames: Record<string, string>;
  /** The knowledge base's embedding model; files before 0.23.3 carry none. */
  knowledge?: { providerId?: string | null; embeddingModel?: string | null } | null;
}

// ─── Export ───────────────────────────────────────────────────────────────────

/**
 * What to put in the file. Ids select individual rows; `null` means "all of
 * this kind", which keeps a full backup honest as new rows are added.
 */
export interface ExportSelection {
  preferences: boolean;
  theme: boolean;
  memories: boolean;
  includeSecrets: boolean;
  providerIds: string[] | null;
  zoneIds: string[] | null;
  skillIds: string[] | null;
  mcpServerIds: string[] | null;
}

export const DEFAULT_EXPORT_SELECTION: ExportSelection = {
  preferences: true,
  theme: true,
  memories: true,
  // Keys go in only when someone asks (5 Dec), the same default as the API.
  includeSecrets: false,
  providerIds: null,
  zoneIds: null,
  skillIds: null,
  mcpServerIds: null,
};

/** What a bundle contains, for the confirmation UI on both ends. */
export interface BundleCounts {
  providers: number;
  zones: number;
  skills: number;
  mcpServers: number;
  memories: number;
}

export function bundleCounts(b: SettingsBundle): BundleCounts {
  return {
    providers: b.providers.length,
    zones: b.zones.length,
    skills: b.skills.length,
    mcpServers: b.mcpServers.length,
    memories: b.memories.length,
  };
}

/** Human-readable "3 providers, 5 zones and 2 skills", skipping empty sections. */
export function describeCounts(c: BundleCounts): string {
  const parts: string[] = [];
  const add = (n: number, one: string, many = one + "s") => {
    if (n > 0) parts.push(`${n} ${n === 1 ? one : many}`);
  };
  add(c.providers, "provider");
  add(c.zones, "zone");
  add(c.skills, "skill");
  add(c.mcpServers, "MCP server");
  add(c.memories, "memory", "memories");
  if (parts.length === 0) return "nothing";
  if (parts.length === 1) return parts[0];
  return parts.slice(0, -1).join(", ") + " and " + parts[parts.length - 1];
}

/**
 * Collect the current setup into a bundle (built in Rust: `export_settings`,
 * also `GET /api/settings/export`). `selection.includeSecrets` controls whether
 * provider API keys and MCP env/header values travel with it.
 */
export function buildSettingsBundle(selection: ExportSelection = DEFAULT_EXPORT_SELECTION): Promise<SettingsBundle> {
  return api.exportSettings(selection);
}

export function serializeSettingsBundle(bundle: SettingsBundle): string {
  return JSON.stringify(bundle, null, 2);
}

// ─── Import planning ──────────────────────────────────────────────────────────

/**
 * What will happen to one incoming row:
 * - `create` — nothing local matches; it's added under its original id.
 * - `update` — a local row has the same id; it's overwritten (a re-import).
 * - `skip`   — a local row has the same name; the local one is kept untouched
 *              and every reference to the incoming row is pointed at it.
 */
export type Disposition = "create" | "update" | "skip";

export interface PlanRow<T> {
  item: T;
  disposition: Disposition;
  /** The local row this resolves to — the incoming id for `create`. */
  targetId: string;
  /** Name of the local row that caused a `skip`, for the preview UI. */
  conflictWith?: string;
}

export interface ImportPlan {
  providers: PlanRow<BundleProvider>[];
  zones: PlanRow<BundleZone>[];
  skills: PlanRow<BundleSkill>[];
  mcpServers: PlanRow<BundleMcpServer>[];
  memories: PlanRow<BundleMemory>[];
  /** Incoming provider id → the provider id this install will actually use. */
  providerIdMap: Record<string, string>;
  /** Incoming zone id → the zone id this install will actually use. */
  zoneIdMap: Record<string, string>;
  /** Names of incoming zones whose provider can't be resolved here at all. */
  unresolvedProviderZones: string[];
  /** Choices left unset afterwards: the provider or zone the file names is neither here nor in it. */
  unset: string[];
  includePreferences: boolean;
  includeTheme: boolean;
  /** The preferences the import would write: no machine-local keys, and an older file's defaults dropped. */
  appSettings: Partial<AppSettings>;
  /** Machine-local settings the file carried, kept from this machine (the API's, openIn, restoreWindow, paths). */
  keptLocal: string[];
  /** The knowledge base's embedding model as the file names it, when the import would set it. */
  knowledge?: SettingsBundle["knowledge"];
  /** What the file says in its own words, to be read before it goes in. */
  words: { kind: string; name: string; texts: ItemText[] }[];
}

/**
 * Work out what an import would do, without writing anything (Rust:
 * `plan_settings_import`). The confirmation UI shows it and `applySettingsBundle`
 * follows the same plan, so what the user is shown and what happens agree.
 */
export function planSettingsImport(bundle: SettingsBundle): Promise<ImportPlan> {
  return api.planSettingsImport(bundle);
}

/** Counts for the confirmation UI: what lands, what's left alone. */
export interface PlanSummary {
  created: BundleCounts;
  updated: BundleCounts;
  skipped: BundleCounts;
  totalSkipped: number;
}

export function summarizePlan(plan: ImportPlan): PlanSummary {
  const blank = (): BundleCounts => ({ providers: 0, zones: 0, skills: 0, mcpServers: 0, memories: 0 });
  const created = blank();
  const updated = blank();
  const skipped = blank();
  const bucket = { create: created, update: updated, skip: skipped };
  const sections: [keyof BundleCounts, PlanRow<{ id: string }>[]][] = [
    ["providers", plan.providers],
    ["zones", plan.zones],
    ["skills", plan.skills],
    ["mcpServers", plan.mcpServers],
    ["memories", plan.memories],
  ];
  for (const [key, rows] of sections) {
    for (const r of rows) bucket[r.disposition][key]++;
  }
  const totalSkipped =
    skipped.providers + skipped.zones + skipped.skills + skipped.mcpServers + skipped.memories;
  return { created, updated, skipped, totalSkipped };
}

// ─── Import ───────────────────────────────────────────────────────────────────

/** Per-section tally of what an import actually wrote, plus anything it skipped. */
export interface ImportResult extends BundleCounts {
  /** Rows left alone because a same-named local row already existed. */
  skipped: number;
  failures: string[];
  /** Zones written without a provider because none could be resolved. */
  unresolvedProviders: string[];
}

/**
 * Write a bundle into this install (Rust: `import_settings`, also
 * `POST /api/settings/import`). Providers go first, preferences last; every id
 * reference is rewritten through the plan's maps; a row that fails is reported
 * and the rest go on. Preferences and theme are written as settings rows, and
 * the window picks them up from `settings-updated`.
 */
export function applySettingsBundle(bundle: SettingsBundle): Promise<ImportResult> {
  return api.importSettings(bundle);
}
