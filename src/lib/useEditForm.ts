import { useKept } from "./kept";
import { meetStored, type EditForm } from "./rebase";

/**
 * A form with a Save button, kept while Settings is closed. What it was opened on is kept with it: the stored item can
 * change meanwhile (an agent, another window, Pause in the list), and Save must not put the old values back over that.
 */
export function useEditForm<T extends { id?: string }>(slot: string) {
  const [form, setForm] = useKept<EditForm<T> | null>(slot, null);
  /** Takes in the item as it is stored now (undefined: deleted). True when the form has news to show before a save. */
  const meet = (id: string, now: T | undefined): boolean => {
    if (!form || form.draft.id !== id) return false;
    setForm((o) => (o && o.draft.id === id ? meetStored(o, now).form : o));
    return meetStored(form, now).news;
  };
  return {
    draft: form?.draft ?? null,
    changed: !!form?.changed,
    /** `was`: the item as stored, where the form fills in more than that. */
    open: (draft: T | null, was = draft) => setForm(draft && was && { draft, was }),
    edit: (f: (d: T) => T) => setForm((o) => o && { ...o, draft: f(o.draft) }),
    /** The item was deleted elsewhere: what is typed stays, and saving makes a new one only when that is asked for. */
    gone: !!form?.gone,
    /** What to save: a deleted item's form has no id any more, so it makes a new one. */
    toSave: form && (form.gone ? { ...form.draft, id: undefined } : form.draft),
    /** Reads the item afresh (`read`: undefined when there is none). True to hold a save back: the form has news to show. */
    look: async (read: () => Promise<T | undefined>): Promise<boolean> => {
      const id = form?.draft.id;
      return !!id && meet(id, await read());
    },
  };
}
