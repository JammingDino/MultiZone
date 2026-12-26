import { useCallback, useMemo, useSyncExternalStore } from "react";
import { wordsOwner } from "./wordsOwner.ts";

/**
 * View-state for UI toggles: which project folders are collapsed, which
 * branches are folded, the Study views, the panel widths. Since 0.21 the keys
 * in [`UI_KEYS`] live in the `ui` settings row, so `GET/PATCH
 * /api/settings/ui` reads and sets them and the window follows a change made
 * there. localStorage (`ui.<key>`) stays as the window's cache, read
 * synchronously at start so nothing flickers, and is what the first sync moves
 * into the row. Other keys (a message's own folds, one per message for ever)
 * stay in this window's storage only.
 */

const PREFIX = "ui.";

/** What the `ui` row holds. A key not in the row is at its default. */
export const UI_KEYS = [
  "sidebarTab", // "recent" (default) | "projects" | "boards"
  "openProjects", // project ids the user unfolded in the sidebar; with neither, only the current project is open
  "collapsedProjects", // project ids the user folded
  "collapsedBranches", // chat ids whose branches are folded
  "sidebarTagFilter", // tag ids the sidebar's chat list is filtered by (any of)
  "sidebarWidth", // px, default 288
  "workspaceWidth", // px, default 360
  "workspace.tab", // the workspace panel's section
  "terminalPanel.collapsed",
  "planReviewList", // a plan shown as a list
  "forkScope", // "visible" | …
  "forkStandalone",
  "study.quizMode", // "focus" | "list"
  "study.deckMode", // "study" | "browse"
  "study.padCols", // "1" | "2" | …
  "study.sheetCols",
  "study.sheetDensity", // "comfortable" | "compact"
  "study.shown", // study projects whose Study tab has been opened for the user once
  "home.start", // the home screen's start: "chat" | "side" (side by side) | "research" | "goal" | "board" | "meeting"
  "home.models", // the models Side by side asks: [{providerId, model}]
  "putAwayNotes", // stop notices dismissed: "<chat id> <when it stopped>"
] as const;
const synced = new Set<string>(UI_KEYS);

type Row = Record<string, unknown>;

function cached(key: string): unknown {
  try {
    const raw = localStorage.getItem(PREFIX + key);
    if (raw === null) return undefined;
    // Older builds stored a choice bare ("focus"), not as JSON.
    try { return JSON.parse(raw); } catch { return raw; }
  } catch {
    return undefined;
  }
}

function cache(key: string, v: unknown) {
  try {
    if (v === undefined || v === null) localStorage.removeItem(PREFIX + key);
    else localStorage.setItem(PREFIX + key, JSON.stringify(v));
  } catch {
    /* storage full / disabled — degrade to in-memory only */
  }
}

let values: Row = Object.fromEntries(UI_KEYS.map((k) => [k, cached(k)]).filter(([, v]) => v !== undefined));
const listeners = new Set<() => void>();
let save: ((patch: Row) => void) | null = null;
/** What was set here and the row isn't known to hold yet: a row read meanwhile is older, so it doesn't undo it. `lost`: it
 *  couldn't be sent, and goes with the next read. `by`: the computer it was set for. */
const unsaved = new Map<string, { v: unknown; by?: string; lost?: boolean }>();
// Once a row has been seen or written, a missing one means deleted (back to
// defaults), not "not moved up yet".
let moved = cached("rowMoved") === true;

// False until this window has read the row itself: the cache can be older than a change made on another device.
let rowRead = false;
export const uiRowRead = () => rowRead;
export const useUiRowRead = () => useSyncExternalStore(subscribe, uiRowRead);

const emit = () => listeners.forEach((l) => l());
const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => { listeners.delete(l); };
};

export function getUi(key: string): unknown {
  if (!(key in values) && !synced.has(key)) values[key] = cached(key);
  return values[key];
}

export function setUi(key: string, v: unknown) {
  values = { ...values, [key]: v };
  cache(key, v);
  if (synced.has(key) && save) { unsaved.set(key, { v, by: wordsOwner() }); save({ [key]: v }); }
  emit();
}

/**
 * Takes the `ui` row as stored. With no row yet, returns what this window has
 * so the caller can write it up (the move from localStorage); otherwise the
 * row wins, a key it lacks going back to its default, and returns null.
 */
export function applyUiRow(stored: Row | null): Row | null {
  if (stored === null) return Object.fromEntries(UI_KEYS.filter((k) => values[k] !== undefined).map((k) => [k, values[k]]));
  const next = { ...values };
  for (const k of UI_KEYS) {
    const v = stored[k] ?? undefined;
    next[k] = v;
    cache(k, v);
  }
  values = next;
  emit();
  return null;
}

type SettingsApi = {
  getSetting: (key: string) => Promise<string | null>;
  patchSetting: (key: string, patch: Row) => Promise<unknown>;
};

/** Reads the row (again, after a write from elsewhere) and applies it. */
export async function loadUiRow(api: SettingsApi) {
  save = (patch) => {
    const settle = (lost: boolean) => { for (const [k, u] of unsaved) if (k in patch && u.v === patch[k]) { if (lost) u.lost = true; else unsaved.delete(k); } };
    api.patchSetting("ui", patch).then(() => settle(false), () => settle(true));
  };
  let raw: string | null;
  try { raw = await api.getSetting("ui"); } catch { return false; } // unreachable: keep the cache
  let stored: Row | null = null;
  try {
    const p = raw ? JSON.parse(raw) : null;
    if (p && typeof p === "object" && !Array.isArray(p)) stored = p;
  } catch { /* unreadable: rewritten from the cache */ }
  if (stored === null && moved && raw === null) stored = {};
  rowRead = true;
  for (const [k, u] of unsaved) if (u.by !== wordsOwner()) unsaved.delete(k); else if (stored) stored[k] = u.v;
  const again = Object.fromEntries([...unsaved].filter(([, u]) => u.lost).map(([k, u]) => { u.lost = false; return [k, u.v]; }));
  const up = applyUiRow(stored);
  if (up) { save(up); emit(); } else if (Object.keys(again).length) save(again);
  moved = true;
  cache("rowMoved", true);
  return true;
}

function useUi(key: string): unknown {
  return useSyncExternalStore(subscribe, () => getUi(key));
}

/**
 * A `Set<string>` of ids whose membership persists under `key`. Use it to track
 * which items are in a non-default view state (e.g. collapsed / expanded).
 */
export function usePersistentSet(key: string): {
  ids: ReadonlySet<string>;
  has: (id: string) => boolean;
  toggle: (id: string) => void;
  set: (id: string, present: boolean) => void;
} {
  const raw = useUi(key);
  const ids = useMemo(
    () => new Set(Array.isArray(raw) ? raw.filter((x): x is string => typeof x === "string") : []),
    [raw],
  );
  const has = useCallback((id: string) => ids.has(id), [ids]);
  const set = useCallback(
    (id: string, present: boolean) => {
      const next = new Set(ids);
      if (present) next.add(id);
      else next.delete(id);
      setUi(key, [...next]);
    },
    [ids, key],
  );
  const toggle = useCallback((id: string) => set(id, !ids.has(id)), [ids, set]);
  return { ids, has, toggle, set };
}

/** A single boolean persisted under `key` (default-aware). */
export function usePersistentBool(key: string, defaultValue: boolean): [boolean, (v: boolean) => void] {
  const raw = useUi(key);
  const value = raw === undefined ? defaultValue : raw === true || raw === "true";
  const update = useCallback((v: boolean) => setUi(key, v), [key]);
  return [value, update];
}

/**
 * A single string persisted under `key`, constrained to a known set.
 *
 * The `allowed` list is what makes this safe to read back: the stored value is
 * writable from outside (the API, an older build), and must not be able to
 * reach code that assumes it is one of today's options.
 */
export function usePersistentChoice<T extends string>(
  key: string,
  defaultValue: T,
  allowed: readonly T[],
): [T, (v: T) => void] {
  const raw = useUi(key);
  const s = raw === undefined || raw === null ? null : (String(raw) as T);
  const value = s !== null && allowed.includes(s) ? s : defaultValue;
  const update = useCallback((v: T) => setUi(key, v), [key]);
  return [value, update];
}

/** Whatever is stored under `key`, for a caller that checks it. */
export function usePersistentValue(key: string): [unknown, (v: unknown) => void] {
  return [useUi(key), useCallback((v: unknown) => setUi(key, v), [key])];
}

