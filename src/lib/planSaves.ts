/** Each plan's step edits, saved one after another and shown before they are: an edit is the whole list, so a second one made
 *  while the first was still being saved was drawn from the list without it, and put the first back. */
const saving = new Map<string, Promise<unknown>>();

export async function savePlanEdit<P>(planId: string, save: () => Promise<P>, show: { saved: (plan: P) => void; failed: () => void }): Promise<void> {
  const run = (saving.get(planId) ?? Promise.resolve()).catch(() => {}).then(save);
  saving.set(planId, run);
  const last = () => saving.get(planId) === run;
  try {
    const plan = await run;
    // An answer with a later edit still on its way would take that edit off the screen.
    if (last()) show.saved(plan);
  } catch (e) {
    if (last()) show.failed();
    throw e;
  } finally {
    if (last()) saving.delete(planId);
  }
}

/** Resolves once the plan's edits so far are saved or refused. */
export const planEditsSaved = (planId: string): Promise<unknown> => (saving.get(planId) ?? Promise.resolve()).catch(() => {});
