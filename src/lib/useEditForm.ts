import { useKept } from "./kept";
import { keyOf } from "./boardLive";
import { meetStored, toSave, type EditForm } from "./rebase";

/**
 * A form with a Save button, kept while Settings is closed. What it was opened on is kept with it: the stored item can
 * change meanwhile (an agent, another window, Pause in the list), and Save must not put the old values back over that.
 */
export function useEditForm<T extends { id?: string }>(slot: string) {
  const [form, setForm] = useKept<EditForm<T> | null>(slot, null);
  /** Forms left with something typed for a look at another item: each is there again when its item is opened. */
  const [aside, setAside] = useKept<EditForm<T>[]>(`${slot}.aside`, []);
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
    open: (draft: T | null, was = draft) => {
      if (!draft || !was) return setForm(null);
      const id = draft.id, left = form && form.draft.id !== id ? form : null;
      if (id && form && !left) return; // open already
      const its = (f: EditForm<T>) => f.draft.id === id && (!!id || keyOf(f.was) === keyOf(was)); // a new one's: started the same way
      setForm(((left || !form) && aside.find(its)) || { draft, was });
      setAside([...aside.filter((f) => f.draft.id !== id), ...(left && keyOf(left.draft) !== keyOf(left.was) ? [left] : [])]);
    },
    edit: (f: (d: T) => T) => setForm((o) => o && { ...o, draft: f(o.draft) }),
    /** The item was deleted elsewhere: what is typed stays, and saving makes a new one only when that is asked for. */
    gone: !!form?.gone,
    toSave: form && toSave(form),
    /** Reads the item afresh (`read`: undefined when there is none). True to hold a save back: the form has news to show. */
    look: async (read: () => Promise<T | undefined>): Promise<boolean> => {
      const id = form?.draft.id;
      return !!id && meet(id, await read());
    },
  };
}
