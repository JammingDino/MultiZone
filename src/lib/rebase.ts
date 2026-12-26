import { isStale, keyOf } from "./boardLive.ts";

const fields = (v: unknown): v is Record<string, unknown> => !!v && typeof v === "object" && !Array.isArray(v);

const inText = (v: unknown) => {
  try { const o: unknown = typeof v === "string" && v.startsWith("{") ? JSON.parse(v) : null; return fields(o) ? o : null; } catch { return null; }
};

/** A list or an object kept as text is the same however it is written out. */
const plain = (v: unknown): unknown => { try { return typeof v === "string" && /^[[{]/.test(v) ? JSON.parse(v) : v; } catch { return v; } };

/**
 * A form opened on `was` and holding `mine`, when `now` is what is stored: each field changed in the form stays as typed,
 * every other one is as stored. Fields inside a field (an automation's config) are told apart the same way.
 */
export function rebase<T>(was: T, mine: T, now: T): T {
  if (keyOf(plain(mine)) === keyOf(plain(was))) return now;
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

/** The same field, as it was sent and as it is stored: the app trims what it stores. */
const alike = (a: unknown, b: unknown) => { const as = (v: unknown) => keyOf(plain(typeof v === "string" ? v.trim() : v)); return as(a) === as(b); };

/**
 * `was` with what `now` shows arrived of `tried`, a save of the form that failed: only its answer may have been lost. Merged from
 * the form before it, a field put back since would take the value it was put back from.
 */
export function landed<T>(was: T, tried: T, now: T): T {
  if (alike(tried, now)) return tried;
  const [a, b, c] = fields(was) && fields(tried) && fields(now) ? [was, tried, now] : [was, tried, now].map(inText);
  if (!a || !b || !c) return was;
  const out: Record<string, unknown> = { ...a };
  for (const k of Object.keys(b)) out[k] = landed(a[k], b[k], c[k]);
  return (typeof was === "string" ? JSON.stringify(out, null, 2) : out) as T;
}
const allLanded = <T>(was: T, tried: T[] = [], now: T) => tried.reduce((w, t) => landed(w, t, now), was);

/**
 * `rebase` for a form with a key in it: one typed here goes only where the form said it would. When `where` was changed
 * elsewhere meanwhile, what the form says stays, and `kept` is called to say so.
 */
export const keepKeys = <P extends object>(keys: (keyof P)[], where: (keyof P)[], kept: () => void) => (was: P, mine: P, now: P): P => {
  const out = rebase(was, mine, now);
  const differ = (a: P, b: P) => (k: keyof P) => keyOf(plain(a[k])) !== keyOf(plain(b[k]));
  if (!keys.some(differ(was, mine)) || !where.some(differ(mine, out))) return out;
  kept();
  return { ...out, ...Object.fromEntries(where.map((k) => [k, mine[k]])) };
};

type Stored = { id: string; updatedAt: number };

export type ProviderForm = { name: string; baseUrl: string; apiKey: string | null; defaultModel: string | null };

/**
 * First-run setup's write. It hears of no change made elsewhere, so it reads the provider first: what wasn't typed here
 * stays as stored, and a key typed here goes to the address it was typed for. `was`: what the form last agreed on.
 */
export async function setupWrite<P extends ProviderForm & Stored>(
  api: { list: () => Promise<P[]>; write: (p: ProviderForm & { id?: string }, readAt?: number) => Promise<P> },
  id: string | null | undefined,
  was: ProviderForm | null | undefined,
  mine: ProviderForm,
): Promise<P> {
  const only = ({ name, baseUrl, apiKey, defaultModel }: ProviderForm) => ({ name, baseUrl, apiKey, defaultModel });
  const now = id ? (await api.list()).find((p) => p.id === id) : undefined;
  if (!now || !was) return api.write(only(mine)); // none yet, or deleted elsewhere: the press asks for one
  return api.write({ id: now.id, ...keepKeys<ProviderForm>(["apiKey"], ["baseUrl"], () => {})(only(was), only(mine), only(now)) }, now.updatedAt);
}

/**
 * Keeps an editor that saves itself in step with the stored item (the zone and skill editors): a change made elsewhere
 * is taken into the form, or the next save would write the old values back over it.
 */
export function keepInStep<P extends object>(merge: (was: P, mine: P, now: P) => P = rebase) {
  type Held = { id: string; form: P; at: number; tried: P[] }; // what the form and the app last agreed on, the version that was, and the saves since that failed
  let held: Held | null = null;
  let left: Held | null = null; // the item shown before this one: its last edit is saved after it is left
  let seen = new Set<number>(); // each `updatedAt` the form already has: read in, or its own saves
  return {
    /** What the form should show now, with what is typed and not saved yet on top; null when it has it all. */
    arrived(item: (P & Stored) | null, mine: () => P): P | null {
      const was = item && held?.id === item.id ? held : null;
      if (held && !was) left = held;
      if (!item) { held = null; return null; }
      if (was && seen.has(item.updatedAt)) return null;
      if (!was) seen = new Set();
      seen.add(item.updatedAt);
      held = { id: item.id, form: item, at: item.updatedAt, tried: [] };
      return was ? merge(allLanded(was.form, was.tried, item), mine(), item) : item;
    },
    /**
     * Saves the form of item `id`, unless it holds nothing new: two windows on one item would go on answering each other.
     * False when there was nothing to write, as when an editor is only opened: nothing to say or to read again then.
     *
     * `write` sends the version the form was read with, so an editor back from no connection can't write its old form over
     * a change it hasn't heard of. When that is refused, `read` gives what is stored now, and the form goes on top of it.
     */
    async save(id: string, form: P, write: (form: P, readAt?: number) => Promise<Stored>, read?: () => Promise<(P & Stored) | undefined>): Promise<boolean> {
      const mine = [held, left].find((h) => h?.id === id);
      if (!mine) { await write(form); return true; } // long moved on: the last edit still goes
      const was = mine.form, at = mine.at, keys = Object.keys(form) as (keyof P)[];
      if (!mine.tried.length && keys.every((k) => keyOf(form[k]) === keyOf(was[k]))) return false;
      const only = (o: P) => Object.fromEntries(keys.map((k) => [k, o[k]])) as P;
      mine.form = form;
      let sent = form;
      try {
        const { updatedAt } = await write(form, at);
        mine.tried = [];
        if (held?.id === id) { seen.add(updatedAt); held.at = Math.max(held.at, updatedAt); }
        return true;
      } catch (e) {
        let why: unknown = e;
        for (let tries = 0; read && tries < 5 && isStale(why); tries++) {
          try {
            const now = await read();
            if (!now) break; // deleted: a save would bring it back
            sent = merge(only(allLanded(was, mine.tried, now)), form, only(now));
            await write(sent, now.updatedAt);
            mine.tried = [];
            return true; // not `seen`: it holds changes the form has yet to take in
          } catch (again) { why = again; }
        }
        if (mine.form === form) mine.form = was;
        mine.tried.push(sent);
        throw why;
      }
    },
  };
}

/** `makes`: the id a new item is saved under, so a second press after an answer that was lost doesn't make another. `tried`: the saves that failed. */
export type EditForm<T> = { draft: T; was: T; changed?: boolean; gone?: boolean; makes?: string; tried?: T[] };

/** What a form saves: a deleted item's has its id no more, nor the version it was read with, so it makes a new one. */
export const toSave = <T extends { id?: string }>(form: EditForm<T>): T =>
  form.gone ? { ...form.draft, id: form.makes, updatedAt: undefined } : form.draft.id ? form.draft : { ...form.draft, id: form.makes };

/**
 * A form with a Save button, told how its item is stored `now` (undefined: deleted elsewhere). `news`: it has something
 * to show first, so a Save waits for another press. A deleted item's form keeps what was typed and is marked `gone`.
 */
export function meetStored<T>(form: EditForm<T>, now: T | undefined): { form: EditForm<T>; news: boolean } {
  if (now === undefined) return { form: form.gone ? form : { ...form, gone: true, makes: crypto.randomUUID() }, news: !form.gone };
  if (!form.gone && keyOf(now) === keyOf(form.was)) return { form, news: false };
  const was = allLanded(form.was, form.tried, now), draft = rebase(was, form.draft, now);
  // Only its own save, whose answer was lost: nothing to show. The version (`updatedAt`) is another all the same.
  if (form.tried && !form.gone && keyOf({ ...was, updatedAt: 0 }) === keyOf({ ...now, updatedAt: 0 })) return { form: { ...form, draft, was: now, tried: undefined }, news: false };
  return { form: { draft, was: now, changed: true }, news: true };
}

/**
 * A new item's form whose create no answer came to, when `now` is what is stored under its id: with nothing typed since there is
 * nothing left to do (null), else it goes on as that item's form.
 */
export function madeAfterAll<T extends { id?: string }>(form: EditForm<T>, now: T): EditForm<T> | null {
  const sent = form.tried!.at(-1)!;
  return keyOf(sent) === keyOf(form.draft) ? null : { draft: rebase({ ...sent, id: now.id }, { ...form.draft, id: now.id }, now), was: now };
}

/** A new item's form that did make `id` after all, which is now opened from the list: saved again, it makes another. */
const another = <T>(f: EditForm<T>, id?: string): EditForm<T> => (id && f.makes === id ? { ...f, makes: crypto.randomUUID() } : f);

/**
 * A form opened on `draft` (`was`: its item as stored) while `form` is open. Null: it is open already. One left with
 * something typed goes `aside`, and is there again when its item, or a new one started the same way, is opened.
 */
export function openEdit<T extends { id?: string }>(form: EditForm<T> | null, aside: EditForm<T>[], draft: T, was: T): { form: EditForm<T>; aside: EditForm<T>[] } | null {
  const its = (f: EditForm<T>) => f.draft.id === draft.id && (!!draft.id || keyOf(f.was) === keyOf(was));
  if (form && its(form)) return null;
  const back = aside.find(its);
  if (form?.makes === draft.id || aside.some((f) => f.makes === draft.id)) [form, aside] = [form && another(form, draft.id), aside.map((f) => another(f, draft.id))];
  return {
    form: !back ? { draft, was, ...(!draft.id && { makes: crypto.randomUUID() }) } : draft.id ? meetStored(back, was).form : back, // changed while it was aside: that shows too
    aside: [...aside.filter((f) => !its(f)), ...(form && keyOf(form.draft) !== keyOf(form.was) ? [form] : [])],
  };
}

/**
 * Makes a new item from a form that can still be typed in: words typed while it was being made go to it too. Tried again
 * after those words were refused, or after an answer that was lost, it writes to the one already made, not to a second.
 * `id`: what an earlier try went out under.
 */
export function maker<F, T extends { id: string }>(id?: string) {
  return async (form: () => F, write: (form: F, id: string) => Promise<T>): Promise<T> => {
    for (;;) {
      const sent = form(), now = await write(sent, (id ??= crypto.randomUUID()));
      if (keyOf(form()) === keyOf(sent)) { id = undefined; return now; }
    }
  };
}
