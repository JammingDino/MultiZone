import { useEffect, useState } from "react";
import { reportError } from "./reportError.ts";

/**
 * What {@link useAutosave} does, without React. One change waits at a time: until its beat is up, or, when its save was
 * refused, until the next change or until the editor is left. A save that fails once the editor is gone is `report`ed:
 * nothing else would say so. `busy` hears +1 for each change on its way to being saved, and -1 once it is there or refused.
 */
export function autosaver(report: (e: unknown) => void, limit = 30_000, busy: (n: 1 | -1) => void = () => {}) {
  type Job = { key: string; write: () => Promise<void> };
  let waiting: Job | null = null;
  let shown: string | null = null;
  /** The last change of each item: an earlier one is never written after it, nor any once the item is deleted. */
  const newest = new Map<string, Job>();
  const old = (job: Job) => newest.get(job.key) !== job;
  /** The save under way per item. One at a time, or a slow one lands over a later one. */
  const saving = new Map<string, Promise<void>>();
  /** One that never answers counts as failed, or nothing after it would be saved. */
  const answered = (write: Job["write"]) => {
    let timer: ReturnType<typeof setTimeout>;
    const late = new Promise<never>((_, no) => { timer = setTimeout(() => no(new Error("Saving took too long.")), limit); });
    return Promise.race([write(), late]).finally(() => clearTimeout(timer));
  };
  const run = (job: Job) => (busy(1), void saving.set(job.key, (saving.get(job.key) ?? Promise.resolve()).then(() => (old(job) ? undefined : answered(job.write))).catch((e) => {
    if (old(job)) return;
    if (shown === job.key) waiting = job;
    else report(e);
  }).finally(() => busy(-1))));
  function leave() {
    const job = waiting;
    waiting = shown = null;
    if (job) run(job);
  }
  return {
    leave,
    /** The item was deleted: writing it again would bring it back. */
    drop() { waiting = null; if (shown) newest.delete(shown); },
    next(key: string | null | undefined, write: (() => Promise<void>) | null, ms: number) {
      if (shown !== (key ?? null)) leave();
      shown = key ?? null;
      if (!key || !write) return;
      const job = (waiting = { key, write });
      newest.set(key, job);
      busy(1);
      let on = true;
      const over = () => { if (on) busy(-1); on = false; };
      const timer = setTimeout(() => {
        over();
        if (waiting !== job) return;
        waiting = null;
        run(job);
      }, ms);
      return () => { clearTimeout(timer); over(); };
    },
  };
}

/** What this page has on its way: the app is told when that begins and ends, and quitting waits a moment for it (`unsaved.rs`). */
let onTheWay = 0, told = false;
function busy(n: 1 | -1) {
  onTheWay += n;
  // After the turn: each key ends one beat and starts the next.
  queueMicrotask(() => {
    if (told === onTheWay > 0) return;
    told = !told;
    const now = told;
    void import("@/lib/tauri").then((api) => api.changesWaiting(now)).catch(() => {});
  });
}

/**
 * An editor that saves itself a beat after the last change. The debounce timer
 * used to go with the editor: Done, Back or opening another item within the
 * beat dropped the last edit (sweep 15). A write still waiting is now made
 * when the editor closes, the page goes (a closed tab, a reload) or it moves to another item (`key` changes), with the
 * values it was scheduled with, so it can't land on the next item.
 *
 * `write` is null while there is nothing to save (no id yet, a blank name). It
 * must reject when the save fails (T199): the change is then tried again when the
 * editor closes. Call the returned function once the item is deleted.
 */
export function useAutosave(key: string | null | undefined, write: (() => Promise<void>) | null, deps: unknown[], ms = 600) {
  const [saver] = useState(() => autosaver(reportError("Your last change wasn't saved"), undefined, busy));
  // eslint-disable-next-line react-hooks/exhaustive-deps
  useEffect(() => saver.next(key, write, ms), [key, ...deps]);
  useEffect(() => {
    window.addEventListener("pagehide", saver.leave);
    return () => { window.removeEventListener("pagehide", saver.leave); saver.leave(); };
  }, [saver]);
  return saver.drop;
}
