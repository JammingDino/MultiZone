// The meeting notebooks this window shows, read once for every card, list and board that shows them, and again when one changes.
import { useEffect, useSyncExternalStore } from "react";
import * as api from "./tauri";
import { isNotFound } from "./goneIsDone";
import { plainError } from "./errors";
import type { Notebook } from "./types";

/** `full`: with what was said. `gone`: this app has no such recording (it is on another device, or deleted). */
export interface Held { nb: Notebook | null; full: boolean; gone: boolean; error: string | null }
const NONE: Held = { nb: null, full: false, gone: false, error: null };
const held = new Map<string, Held>(), users = new Map<string, number>(), reading = new Map<string, boolean>();
export const noteWatch = new Set<(id: string) => void>();
const put = (id: string, h: Held) => { held.set(id, h); noteWatch.forEach((f) => f(id)); };
export const noteOf = (id: string): Held => held.get(id) ?? NONE;
/** Its words are not kept for nobody. */
const brief = (nb: Notebook): Notebook => ({ ...nb, segments: [], lines: [], timeline: [], entries: [] });
/** What a change of it answered: shown at once, before the news of it comes round. Answered after its last card went, it isn't kept as whole: no news of it is read from then on. */
export const putNote = (nb: Notebook) => put(nb.id, users.has(nb.id) ? { nb, full: true, gone: false, error: null } : { nb: brief(nb), full: false, gone: false, error: null });

function read(id: string) {
  if (reading.has(id)) { reading.set(id, true); return; } // changed while it was being read: once more after
  reading.set(id, false);
  void api.getNotebook(id).then(putNote, (e) => put(id, isNotFound(e) ? { ...noteOf(id), nb: null, gone: true, error: null } : { ...noteOf(id), error: plainError(e) }))
    .then(() => { const again = reading.get(id); reading.delete(id); if (again) read(id); });
}
/** Read it once more, after a try that failed. */
export const readAgain = (id: string) => { put(id, { ...noteOf(id), error: null }); read(id); };
let hears = false;
function listen() {
  if (hears) return;
  hears = true;
  void api.onNotebooksChanged((e) => { if (users.get(e.id)) read(e.id); boards.forEach((f) => f(e.boardId)); });
  void api.onBoardsChanged((e) => { if (e.deleted) boards.forEach((f) => f(e.id)); }); // its notebooks went with it
}
const watch = (f: () => void) => { const g = () => f(); noteWatch.add(g); return () => void noteWatch.delete(g); };
/** Notebook `id` with all that was said, for as long as something shows it. */
export function useNote(id: string): Held {
  useEffect(() => {
    listen();
    users.set(id, (users.get(id) ?? 0) + 1);
    if (!noteOf(id).full) read(id);
    return () => { const n = users.get(id)! - 1; users.set(id, n); if (!n) { users.delete(id); const h = held.get(id); if (h?.nb) held.set(id, { ...h, full: false, nb: brief(h.nb) }); } };
  }, [id]);
  return useSyncExternalStore(watch, () => noteOf(id));
}

/** Told which board's notebooks changed. */
const boards = new Set<(boardId?: string) => void>();
/** Read again after a gap in the events: any of them may have changed in it. */
export const rereadNotes = () => { users.forEach((_, id) => read(id)); boards.forEach((f) => f()); };
/** The notebooks of board `boardId` (all of them without), names and states only, as they change. */
export function watchNotes(boardId: string | undefined, got: (all: Notebook[]) => void): () => void {
  let off = false, soon = 0;
  const ask = () => void api.listNotebooks(boardId, true).then((l) => {
    if (off) return;
    for (const nb of l) if (!held.get(nb.id)?.full) put(nb.id, { nb, full: false, gone: false, error: null });
    got(l);
  }, () => {}); // not read (the app is away): what is shown stays, and the next change asks again
  const hear = (b?: string) => { if (boardId && b && b !== boardId) return; window.clearTimeout(soon); soon = window.setTimeout(ask, 150); };
  listen(); boards.add(hear); ask();
  return () => { off = true; window.clearTimeout(soon); boards.delete(hear); };
}

/** Which notebooks' cards are in sight, by the card: one that records out of sight has its Stop at the corner instead. */
const sights = new Map<object, string>(), sightWatch = new Set<() => void>();
export function seenNote(card: object, id: string | null) {
  if ((sights.get(card) ?? null) === id) return;
  if (id === null) sights.delete(card); else sights.set(card, id);
  sightWatch.forEach((f) => f());
}
export const useSeen = (id: string) => useSyncExternalStore((f) => { sightWatch.add(f); return () => void sightWatch.delete(f); }, () => [...sights.values()].includes(id));

/** The boards in view, each showing what records on it: anything else recording is shown by the app itself (NotebookElsewhere). */
const up = new Map<string, number>(), upWatch = new Set<() => void>();
export function boardUp(id: string): () => void {
  const n = (by: number) => { const k = (up.get(id) ?? 0) + by; if (k) up.set(id, k); else up.delete(id); upWatch.forEach((f) => f()); };
  n(1);
  return () => n(-1);
}
export const useBoardUp = (id: string) => useSyncExternalStore((f) => { upWatch.add(f); return () => void upWatch.delete(f); }, () => up.has(id));
