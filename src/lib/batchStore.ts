import type { StateCreator } from "zustand";

/**
 * Store writes inside `batchUpdates` notify each subscriber once, at the end
 * (0.22). The stream drain applies a burst of events one write at a time, and
 * every write woke every subscribed component: hundreds of events times
 * hundreds of subscribers queued millions of React updates before the one
 * render, and React's update queue keeps its high-water size — ~190 MB of heap
 * after a few minutes of four chats streaming. Listeners see (final state,
 * state before the batch), which is what each would have concluded anyway.
 */
let depth = 0;
const pending = new Set<() => void>();

export function batchUpdates(fn: () => void) {
  depth++;
  try {
    fn();
  } finally {
    if (--depth === 0) {
      const run = [...pending];
      pending.clear();
      // Every held listener is released even if one throws: one left out would
      // stay held, and miss every batched write after this one.
      let failed: { error: unknown } | null = null;
      for (const f of run) {
        try { f(); } catch (error) { failed ??= { error }; }
      }
      if (failed) throw failed.error;
    }
  }
}

export const batchable =
  <T,>(create: StateCreator<T, [], []>): StateCreator<T, [], []> =>
  (set, get, api) => {
    const subscribe = api.subscribe;
    api.subscribe = (listener) => {
      let held = false;
      let before: T;
      const flush = () => {
        held = false;
        listener(api.getState(), before);
      };
      const unsubscribe = subscribe((state, prev) => {
        if (depth === 0) return listener(state, prev);
        if (!held) {
          held = true;
          before = prev;
          pending.add(flush);
        }
      });
      return () => {
        pending.delete(flush);
        unsubscribe();
      };
    };
    return create(set, get, api);
  };
