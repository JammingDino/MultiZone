import { useEffect, useRef } from "react";

/**
 * An editor that saves itself a beat after the last change. The debounce timer
 * used to go with the editor: Done, Back or opening another item within the
 * beat dropped the last edit (sweep 15). A write still waiting is now made
 * when the editor closes or moves to another item (`key` changes), with the
 * values it was scheduled with, so it can't land on the next item.
 *
 * `write` is null while there is nothing to save (no id yet, a blank name).
 */
export function useAutosave(key: string | null | undefined, write: (() => Promise<void>) | null, deps: unknown[], ms = 600) {
  const pending = useRef<{ key: string; write: () => Promise<void> } | null>(null);
  useEffect(() => {
    const prev = pending.current;
    if (prev && prev.key !== key) {
      pending.current = null;
      void prev.write();
    }
    if (!key || !write) {
      pending.current = null;
      return;
    }
    const mine = { key, write };
    pending.current = mine;
    const timer = setTimeout(() => {
      if (pending.current === mine) pending.current = null;
      void write();
    }, ms);
    return () => clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, ...deps]);
  useEffect(() => () => {
    const p = pending.current;
    pending.current = null;
    void p?.write();
  }, []);
}
