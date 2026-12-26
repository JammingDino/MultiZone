// What the reader opened inside a chat's turns (steps, tool output, sources, a table shown as a chart), kept outside the
// components: the thread draws only the turns near the view, so a turn scrolled out and back is a new component.
// Per chat, and forgotten with the chat's messages (`forgetKept`, where the store lets a chat's messages go).
import { createContext, useCallback, useContext, useMemo, useRef, useState, type ReactNode } from "react";

const kept = new Map<string, Map<string, unknown>>();
type Scope = { chat: string; path: string };
const KeptContext = createContext<Scope | null>(null);

/** Names a part of a chat (a turn, a zone's answer in it, a tool step) for the state kept inside it. */
export function KeptScope({ chat, id, children }: { chat?: string; id: string; children: ReactNode }) {
  const up = useContext(KeptContext);
  const c = chat ?? up?.chat;
  const path = up && !chat ? `${up.path}/${id}` : id;
  // The same object while nothing changed, or every block in the turn would redraw with each token of the thread.
  const value = useMemo(() => (c ? { chat: c, path } : null), [c, path]);
  return value ? <KeptContext.Provider value={value}>{children}</KeptContext.Provider> : <>{children}</>;
}

/**
 * `useState` that outlives the component, under `slot` in the nearest `KeptScope`. Outside one it is plain `useState`.
 * `restored` says the value came back from before, so an effect that opens or closes a block on mount can leave it.
 */
export function useKept<T>(slot: string, initial: T | (() => T)): [T, (next: T | ((was: T) => T)) => void, boolean] {
  const scope = useContext(KeptContext);
  const map = scope ? kept.get(scope.chat) : undefined;
  const key = scope ? `${scope.path}|${slot}` : "";
  const [restored] = useState(() => !!map?.has(key));
  const [value, setValue] = useState<T>(() => (map?.has(key) ? (map.get(key) as T) : typeof initial === "function" ? (initial as () => T)() : initial));
  // Kept at once, not when React gets to the state: a form let go of as it closes is gone from the page before that.
  const now = useRef(value);
  const set = useCallback((next: T | ((was: T) => T)) => {
    let m = scope ? kept.get(scope.chat) : undefined;
    const was = m?.has(key) ? (m.get(key) as T) : now.current;
    const v = typeof next === "function" ? (next as (was: T) => T)(was) : next;
    now.current = v;
    if (scope) {
      if (!m) kept.set(scope.chat, (m = new Map()));
      m.set(key, v);
    }
    setValue(() => v);
  }, [scope, key]);
  return [value, set, restored];
}

/**
 * What a new thing's form starts from: what was typed when one was last begun the same way (Settings was closed on it),
 * else `begun`. The second is told each change, and null once it is made or cancelled. In memory only: it may hold a key.
 */
export function useNewDraft<T>(slot: string, begun: T): [T, (now: T | null | ((was: T | null) => T | null)) => void] {
  const [key] = useState(() => `${slot}:${contentKey(JSON.stringify(begun))}`);
  const [kept, keep] = useKept<T | null>(key, null);
  const [start] = useState(kept ?? begun);
  return [start, keep];
}

/** Lets go of what was kept for these chats. */
export function forgetKept(chats: Iterable<string>): void {
  for (const c of chats) kept.delete(c);
}

/** A short, stable name for a block from its content (a diagram's source, a table's cells). */
export function contentKey(text: string): string {
  let h = 5381;
  for (let i = 0; i < text.length; i++) h = ((h << 5) + h + text.charCodeAt(i)) | 0;
  return `${text.length}.${(h >>> 0).toString(36)}`;
}
