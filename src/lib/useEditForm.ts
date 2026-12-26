import { useRef } from "react";
import { useKept } from "./kept";
import { madeAfterAll, meetStored, openEdit, toSave, type EditForm } from "./rebase";

/**
 * A form with a Save button, kept while Settings is closed. What it was opened on is kept with it: the stored item can
 * change meanwhile (an agent, another window, Pause in the list), and Save must not put the old values back over that.
 */
export function useEditForm<T extends { id?: string }>(slot: string) {
  const [form, setForm] = useKept<EditForm<T> | null>(slot, null);
  const latest = useRef(form);
  latest.current = form;
  /** Forms left with something typed for a look at another item: each is there again when its item is opened. */
  const [aside, setAside] = useKept<EditForm<T>[]>(`${slot}.aside`, []);
  /** Takes in the item as it is stored now (undefined: deleted). True when the form has news to show before a save. */
  const meet = (id: string, now: T | undefined): boolean => {
    if (!form || form.draft.id !== id) return false;
    setForm((o) => (o && o.draft.id === id ? meetStored(o, now).form : o));
    const met = meetStored(form, now);
    latest.current = met.form; // a save goes on from here, before the next render
    return met.news;
  };
  return {
    draft: form?.draft ?? null,
    changed: !!form?.changed,
    /** `was`: the item as stored, where the form fills in more than that. */
    open: (draft: T | null, was = draft) => {
      if (!draft || !was) return setForm(null);
      const next = openEdit(form, aside, draft, was);
      if (!next) return;
      setForm(next.form);
      setAside(next.aside);
    },
    edit: (f: (d: T) => T) => setForm((o) => o && { ...o, draft: f(o.draft) }),
    /** The item was deleted elsewhere: what is typed stays, and saving makes a new one only when that is asked for. */
    gone: !!form?.gone,
    /** Sends the form. A save that fails is kept in mind: only its answer may have been lost. */
    save: async (write: (item: T) => Promise<unknown>) => {
      const sent = latest.current!;
      try { await write(toSave(sent)); }
      catch (e) { setForm((o) => (o && o.draft.id === sent.draft.id && o.makes === sent.makes ? { ...o, tried: [...(o.tried ?? []), sent.draft] } : o)); throw e; }
    },
    /**
     * Reads the item afresh (`read`: undefined when there is none). True to hold a save back: the form has news to show, or it
     * was a new one's whose create did land, though no answer came.
     */
    look: async (read: (id: string) => Promise<T | undefined>): Promise<boolean> => {
      const id = form?.draft.id;
      if (id) return meet(id, await read(id));
      const makes = form?.tried && form.makes, now = makes ? await read(makes) : undefined;
      if (now) setForm((o) => (o?.tried && o.makes === makes ? madeAfterAll(o, now) : o));
      return !!now;
    },
  };
}
