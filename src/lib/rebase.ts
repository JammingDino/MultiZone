import { keyOf } from "./boardLive.ts";

const fields = (v: unknown): v is Record<string, unknown> => !!v && typeof v === "object" && !Array.isArray(v);

const inText = (v: unknown) => {
  try { const o: unknown = typeof v === "string" && v.startsWith("{") ? JSON.parse(v) : null; return fields(o) ? o : null; } catch { return null; }
};

/**
 * A form opened on `was` and holding `mine`, when `now` is what is stored: each field changed in the form stays as typed,
 * every other one is as stored. Fields inside a field (an automation's config) are told apart the same way.
 */
export function rebase<T>(was: T, mine: T, now: T): T {
  if (keyOf(mine) === keyOf(was)) return now;
  if (!fields(was) || !fields(mine) || !fields(now)) {
    // A zone's tool settings are an object kept as text: told apart the same way.
    const [a, b, c] = [was, mine, now].map(inText);
    if (!a || !b || !c) return mine;
    const out = rebase(a, b, c);
    return out === c ? now : (JSON.stringify(out, null, 2) as T);
  }
  const out: Record<string, unknown> = {};
  for (const k of Object.keys({ ...now, ...mine })) out[k] = rebase(was[k], mine[k], now[k]);
  return out as T;
}

type Stored = { id: string; updatedAt: number };

/**
 * Keeps an editor that saves itself in step with the stored item (the zone and skill editors): a change made elsewhere
 * is taken into the form, or the next save would write the old values back over it.
 */
export function keepInStep<P extends object>() {
  let held: { id: string; form: P } | null = null; // what the form and the app last agreed on
  let seen = new Set<number>(); // each `updatedAt` the form already has: read in, or its own saves
  return {
    /** What the form should show now, with what is typed and not saved yet on top; null when it has it all. */
    arrived(item: (P & Stored) | null, mine: () => P): P | null {
      const was = item && held?.id === item.id ? held : null;
      if (!item) { held = null; return null; }
      if (was && seen.has(item.updatedAt)) return null;
      if (!was) seen = new Set();
      seen.add(item.updatedAt);
      held = { id: item.id, form: item };
      return was ? rebase(was.form, mine(), item) : item;
    },
    /**
     * Saves the form of item `id`, unless it holds nothing new: two windows on one item would go on answering each other.
     * False when there was nothing to write, as when an editor is only opened: nothing to say or to read again then.
     */
    async save(id: string, form: P, write: (form: P) => Promise<Stored>): Promise<boolean> {
      const was = held;
      if (was?.id !== id) { await write(form); return true; } // moved on to another item: the last edit still goes
      if ((Object.keys(form) as (keyof P)[]).every((k) => keyOf(form[k]) === keyOf(was.form[k]))) return false;
      const mine = held = { id, form };
      try {
        const { updatedAt } = await write(form);
        if (held?.id === id) seen.add(updatedAt);
        return true;
      } catch (e) {
        if (held === mine) held = was;
        throw e;
      }
    },
  };
}

export type EditForm<T> = { draft: T; was: T; changed?: boolean; gone?: boolean };

/** What a form saves: a deleted item's has no id any more, nor the version it was read with, so it makes a new one. */
export const toSave = <T extends { id?: string }>(form: EditForm<T>): T => (form.gone ? { ...form.draft, id: undefined, updatedAt: undefined } : form.draft);

/**
 * A form with a Save button, told how its item is stored `now` (undefined: deleted elsewhere). `news`: it has something
 * to show first, so a Save waits for another press. A deleted item's form keeps what was typed and is marked `gone`.
 */
export function meetStored<T>(form: EditForm<T>, now: T | undefined): { form: EditForm<T>; news: boolean } {
  if (now === undefined) return { form: { ...form, gone: true }, news: !form.gone };
  if (!form.gone && keyOf(now) === keyOf(form.was)) return { form, news: false };
  return { form: { draft: rebase(form.was, form.draft, now), was: now, changed: true }, news: true };
}
