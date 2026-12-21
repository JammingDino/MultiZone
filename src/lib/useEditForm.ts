import { keyOf } from "./boardLive";
import { useKept } from "./kept";
import { rebase } from "./rebase";

/**
 * A form with a Save button, kept while Settings is closed. What it was opened on is kept with it: the stored item can
 * change meanwhile (an agent, another window, Pause in the list), and Save must not put the old values back over that.
 */
export function useEditForm<T extends { id?: string }>(slot: string) {
  const [form, setForm] = useKept<{ draft: T; was: T; changed?: boolean } | null>(slot, null);
  return {
    draft: form?.draft ?? null,
    changed: !!form?.changed,
    /** `was`: the item as stored, where the form fills in more than that. */
    open: (draft: T | null, was = draft) => setForm(draft && was && { draft, was }),
    edit: (f: (d: T) => T) => setForm((o) => o && { ...o, draft: f(o.draft) }),
    /** Takes in the item as it is stored now. True when it had changed: the form shows it, to be looked at before it is saved. */
    meet: (now: T | undefined): boolean => {
      if (!form || !now || now.id !== form.draft.id || keyOf(now) === keyOf(form.was)) return false;
      setForm((o) => o && { draft: rebase(o.was, o.draft, now), was: now, changed: true });
      return true;
    },
  };
}
