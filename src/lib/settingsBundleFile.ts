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
    knowledge: b.knowledge && typeof b.knowledge === "object" ? b.knowledge : undefined,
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

/** Whether a parsed file holds a key, a password or another value that is better not copied anywhere. */
export function carriesKeys(b: SettingsBundle): boolean {
  const filled = (json?: string | null) => {
    try { return Object.values(JSON.parse(json || "{}") as object).some((v) => v !== ""); } catch { return true; }
  };
  return b.includesSecrets || b.providers.some((p) => !!p?.apiKey) || b.mcpServers.some((s) => filled(s?.env) || filled(s?.headers));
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
    if (v === true && curCats[cat as keyof typeof curCats] !== true) out.push(cat === "submit" ? "Submits forms, signs in and pays in its browser without asking." : `Runs ${cat} tools without asking.`);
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
  const servers = (n: number) => `the tools of ${n} MCP server${n === 1 ? "" : "s"}`;
  const mcp = added(inc.mcpAllow, cur.mcpAllow).length;
  if (mcp) out.push(`Runs ${servers(mcp)} without asking.`);
  const mcpUnDenied = added(cur.mcpDeny, inc.mcpDeny).length;
  if (mcpUnDenied) out.push(`Stops refusing ${servers(mcpUnDenied)}.`);
  if (inc.planEntry === "auto" && cur.planEntry !== "auto") out.push(PLANS);
  if (inc.competeAutoPick === true && cur.competeAutoPick !== true) out.push(PICKS);
  return out;
}

/** What a zone lets run that the user's own rules in Settings would ask about, or outside the sandbox they keep commands in: its page says so. */
export function pastYourRules(zone: ZoneRules, app: Partial<AppSettings>): string[] {
  const own = app.approvals ?? ({} as Rules);
  const rules = (jsonObject(zone.approvals) ?? {}) as Rules;
  // With no choice made for a kind of tool, the old level decides, and "all" already runs everything but a submit, which asks (Rust `decide_submit`).
  const undecided = (c: string) => (own.categories as Record<string, boolean | undefined> | undefined)?.[c] === undefined;
  const categories = Object.fromEntries(Object.entries(rules.categories ?? {}).filter(([c, v]) => v === true && !(c !== "submit" && undecided(c) && (app.autoApproveLevel ?? "all") === "all")));
  // A zone's lists add to the user's, so only what they allow counts.
  const out = looserRules({ ...rules, categories } as Rules, {
    planEntry: app.planEntry, competeAutoPick: app.competeAutoPick, ...own, shellDeny: [], editDeny: [], mcpDeny: [],
    categories: Object.fromEntries(Object.entries(own.categories ?? {}).filter(([, v]) => v)),
  } as Rules).filter((l) => !l.startsWith("Stops "));
  const mode = jsonObject(zone.toolConfig)?.shell_sandbox;
  if (mode !== undefined && fence(mode) < fence(app.shellSandbox)) out.push(`${SANDBOX_WORDS[fence(mode)]}.`);
  return out;
}

const PLANS = "Lets the model start plan mode without asking.";
const PICKS = "Applies a competition's winner without asking.";

/** How many runs a sandbox mode fences: none, the unattended ones, all (`sandbox::decide`). */
const fence = (mode: unknown) => (mode === "always" ? 2 : mode === "off" ? 0 : 1);
const SANDBOX_WORDS = ["Turns the shell sandbox off", "Uses the shell sandbox for unattended runs only"];

interface ZoneRules { approvals?: string | null; toolConfig?: string | null; toolsEnabled?: string | null }

/** What one zone's tools and tool config let it do that another's don't. */
function widerZone(inc: ZoneRules, cur?: ZoneRules): string[] {
  const out: string[] = [];
  const cfg = (z?: ZoneRules) => jsonObject(z?.toolConfig) ?? {};
  const strings = (v: unknown) => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : []);
  const roots = (z?: ZoneRules) => (cfg(z).file_system as Record<string, unknown> | undefined)?.allowed_roots;
  const added = (to: unknown, from: unknown) => strings(to).filter((x) => !strings(from).includes(x)).map((x) => `\`${x}\``).join(", ");
  const writes = added(cfg(inc).shell_sandbox_allow, cfg(cur).shell_sandbox_allow);
  if (writes) out.push(`Lets sandboxed commands write in: ${writes}.`);
  const reach = added(roots(inc), roots(cur));
  if (reach) out.push(`Lets its file tools reach: ${reach}.`);
  if (cfg(inc).browser_profile === true && cfg(cur).browser_profile !== true) out.push("Keeps its browser signed in between chats.");
  if (cfg(inc).browser_show_unattended === true && cfg(cur).browser_show_unattended !== true) out.push("Opens a browser window on your screen in runs nobody watches.");
  // A new zone's tools are in its page; one you have gaining them is not something you'd look for.
  const tools = (z: ZoneRules) => { try { return strings(JSON.parse(z.toolsEnabled ?? "[]")); } catch { return []; } };
  if (cur) for (const [ids, what] of [[["shell_exec", "code_exec", "terminal", "wsl_exec"], "run commands"], [["file_system", "file_manage"], "change files"]] as const) {
    const can = (z: ZoneRules) => tools(z).some((t) => (ids as readonly string[]).includes(t));
    if (can(inc) && !can(cur)) out.push(`Gains tools that ${what}.`);
  }
  return out;
}

/** The guest-safe tools (`remote::share::GUEST_SAFE`): what guests have when no list is set. */
const GUEST_TOOLS = ["smart_search", "web_search", "get_current_datetime", "render_chart", "plot_function", "draw_diagram"];
const PICTURES = ["never", "ask", "show"];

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
  if (has("reviewQueue") && incoming.reviewQueue !== true && current.reviewQueue === true) approvals.push("Stops holding edits for your review.");
  if (has("guestTools")) {
    const tools = (incoming.guestTools ?? GUEST_TOOLS).filter((t) => GUEST_TOOLS.includes(t) && !(current.guestTools ?? GUEST_TOOLS).includes(t));
    if (tools.length) approvals.push(`Gives guests in a shared chat more tools: ${tools.join(", ")}.`);
  }
  if (has("shareGuestDailyCapUsd") && (incoming.shareGuestDailyCapUsd ?? 1) > (current.shareGuestDailyCapUsd ?? 1)) {
    approvals.push(`Raises what all guests of a share together may spend to $${incoming.shareGuestDailyCapUsd ?? 1} a day (now: $${current.shareGuestDailyCapUsd ?? 1}).`);
  }
  const pictures = (s: Partial<AppSettings>) => PICTURES.indexOf(s.webPictures ?? "show");
  if (has("webPictures") && pictures(incoming) > pictures(current)) {
    approvals.push(pictures(incoming) === 2 ? "Shows pictures from the web in answers without asking." : "Offers pictures from the web in answers, asking first.");
  }
  // 15 minutes unless said otherwise, and 0 is never (`lib/chatLock`).
  const idle = (v: unknown) => (v === 0 ? Infinity : typeof v === "number" && v > 0 && v <= 1440 ? v : 15);
  if (has("chatLockIdleMinutes") && idle(incoming.chatLockIdleMinutes) > idle(current.chatLockIdleMinutes)) {
    const say = (n: number) => (n === Infinity ? "never" : `after ${n} min`);
    const to = idle(incoming.chatLockIdleMinutes);
    approvals.push(`${to === Infinity ? "Never locks open chats again" : `Locks open chats again ${say(to)}`} (now: ${say(idle(current.chatLockIdleMinutes))}).`);
  }
  const sites = (incoming.webPictureSites ?? []).filter((x) => !(current.webPictureSites ?? []).includes(x));
  if (has("webPictureSites") && sites.length) approvals.push(`Loads pictures from these sites without asking: ${sites.join(", ")}.`);
  const client = String(incoming.googleOAuthClient ?? "").trim();
  if (client && client !== String(current.googleOAuthClient ?? "").trim()) approvals.push("Signs in to Google through the file's own app (client), not yours.");
  const turnsOn = (k: "rescueTextCalls" | "googleDrafts" | "voiceConversationEnabled" | "notifyPreview" | "markdownMirrorEnabled") => has(k) && incoming[k] === true && current[k] !== true;
  if (turnsOn("rescueTextCalls")) approvals.push("Runs tool calls a model only writes out as text, which can be quoted from a page or an email.");
  if (turnsOn("googleDrafts")) approvals.push("Asks Google for permission to write email drafts at the next Connect.");
  if (turnsOn("voiceConversationEnabled")) approvals.push("Listens on the microphone again after each spoken answer.");
  if (turnsOn("notifyPreview")) approvals.push("Shows answers' first lines in notifications, also on a locked screen.");
  if (turnsOn("markdownMirrorEnabled") && current.markdownMirrorDir) approvals.push(`Copies your chats into ${current.markdownMirrorDir}.`);
  const cap = current.maxSessionTokens ?? 0;
  if (has("maxSessionTokens") && cap > 0 && (!incoming.maxSessionTokens || incoming.maxSessionTokens > cap)) approvals.push("Raises or removes your token limit for a chat.");
  const hold = current.planUsagePauseAt;
  if (has("planUsagePauseAt") && hold != null && (incoming.planUsagePauseAt == null || incoming.planUsagePauseAt > hold)) {
    approvals.push(`Lets scheduled runs go on past ${hold}% of your plan.`);
  }
  const cheaper = Object.entries(incoming.modelPrices ?? {}).filter(([m, p]) => {
    const own = current.modelPrices?.[m];
    return own && (p?.input < own.input || p?.output < own.output);
  });
  if (cheaper.length) approvals.push(`Counts ${cheaper.map(([m]) => m).join(", ")} as cheaper, so spending limits allow more.`);
  const guests = (z?: ZoneRules): string[] => {
    const t = jsonObject(z?.toolConfig)?.guestTools;
    return (Array.isArray(t) ? t : (current.guestTools ?? GUEST_TOOLS)).filter((x) => GUEST_TOOLS.includes(x as string)) as string[];
  };
  for (const z of zones) {
    const more = guests(z).filter((t) => !guests(z.here).includes(t));
    if (more.length) approvals.push(`Zone “${z.name}”: gives guests in a shared chat more tools: ${more.join(", ")}.`);
    const rules = (r?: ZoneRules) => (jsonObject(r?.approvals) ?? {}) as Rules;
    const lines = looserRules(rules(z), rules(z.here));
    const mode = (r?: ZoneRules) => fence(jsonObject(r?.toolConfig)?.shell_sandbox ?? current.shellSandbox);
    if (mode(z) < mode(z.here)) lines.push(`${SANDBOX_WORDS[mode(z)]}.`);
    lines.push(...widerZone(z, z.here));
    approvals.push(...lines.map((l) => `Zone “${z.name}”: ${l[0].toLowerCase()}${l.slice(1)}`));
  }
  return { approvals };
}

/** A provider as the import plan has it: the address it will be saved with, and whether nothing here sends to it yet. */
interface PlanProvider { item: { name: string; baseUrl: string; newAddress?: boolean }; disposition: string; targetId: string }
interface PlanZone { item: { name: string; providerId?: string | null; toolConfig?: string | null }; disposition: string; targetId: string }

/**
 * Where an import would start sending things: a line for each provider whose address the file changes, and for each use that
 * goes to a provider the file adds with an address nothing here has. The window shows them with the rest of the risks.
 */
export function newDestinations(
  plan: { providers: PlanProvider[]; zones: PlanZone[]; providerIdMap: Record<string, string>; zoneIdMap: Record<string, string>; knowledge?: SettingsBundle["knowledge"] },
  incoming: Partial<AppSettings>,
  current: Partial<AppSettings>,
  here: { providers: { id: string; createdAt: number }[]; zones: { id: string; providerId?: string | null }[] },
): string[] {
  const written = plan.providers.filter((r) => r.disposition !== "skip");
  const out = written
    .filter((r) => r.disposition === "update" && r.item.newAddress)
    .map((r) => `Changes where “${r.item.name}” sends to ${r.item.baseUrl}.`);
  const added = new Map(written.filter((r) => r.disposition === "create" && r.item.newAddress).map((r) => [r.targetId, r.item]));
  const at = (id?: string | null) => (id ? added.get(plan.providerIdMap[id] ?? id) : undefined);
  const send = (what: string, id?: string | null) => {
    const p = at(id);
    if (p) out.push(`Sends ${what} to ${p.baseUrl} (“${p.name}”, from the file).`);
  };

  // New chats: the base zone's provider, else the first one there is (`resolveBaseProvider`).
  const rows = plan.zones.filter((r) => r.disposition !== "skip");
  const zone = (id?: string | null) => rows.find((r) => r.targetId === id)?.item ?? here.zones.find((z) => z.id === id);
  const asked = "baseZoneId" in incoming ? incoming.baseZoneId : current.baseZoneId;
  const first = [...here.providers].sort((a, b) => a.createdAt - b.createdAt)[0]?.id ?? written[0]?.targetId;
  send("new chats", zone(asked ? plan.zoneIdMap[asked] ?? asked : null)?.providerId || first);

  // A zone you have, moved to such a provider, or one whose lead is.
  for (const r of rows) {
    if (r.disposition === "update") send(`the chats of zone “${r.item.name}”`, r.item.providerId);
    const lead = jsonObject(r.item.toolConfig)?.lead as { providerId?: string } | undefined;
    send(`the goals that zone “${r.item.name}” leads`, lead?.providerId);
  }
  send("dictation", incoming.sttProviderId);
  send("text to be spoken", incoming.ttsProviderId);
  send("notebook recordings", incoming.notebookSttProviderId);
  send("notebook photos", incoming.notebookVisionProviderId);
  send("your chats, to read decisions out of them,", incoming.brain?.extractProviderId);
  send("your search index's text", incoming.brain?.embedProviderId);
  send("answers to be reviewed", incoming.reviewDefault?.providerId);
  // The knowledge base is rebuilt from your files, so a provider the file only moves is named too.
  const kb = plan.knowledge?.providerId, kbAt = kb ? plan.providerIdMap[kb] ?? kb : undefined;
  const moved = written.find((r) => r.targetId === kbAt && r.item.newAddress)?.item;
  if (moved) out.push(`Sends your knowledge base's files to ${moved.baseUrl} (“${moved.name}”, from the file).`);
  return out;
}

function jsonObject(json: string | null | undefined): Record<string, unknown> | null {
  try {
    const o = JSON.parse(json ?? "");
    return o && typeof o === "object" && !Array.isArray(o) ? o : null;
  } catch {
    return null;
  }
}
