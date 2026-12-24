import { useEffect, useState } from "react";
import { Copy, LayoutTemplate, Trash2 } from "lucide-react";
import { Modal, ModalTitle } from "@/components/common/Modal";
import { useConfirmDelete } from "@/components/common/ConfirmDelete";
import { reportError } from "@/lib/reportError";
import { plainError } from "@/lib/errors";
import { templateHistory, type GoalTemplate } from "@/lib/goals";
import * as api from "@/lib/tauri";
import { oneAtATime } from "@/lib/oneAtATime";

const BTN = "inline-flex items-center gap-1.5 rounded-md border border-[var(--color-border)] px-2.5 py-1 text-xs coarse:min-h-11 coarse:py-2 hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50";

// "New goal from template..." in the palette opens the Goals page with the list already showing. The form may not be
// mounted yet, so the ask is kept until it is, and also sent as an event for a form that is.
let asked = false;
const EVENT = "mz-goal-template";
/** A blank written {{thing}} reads as "…" in a list of names. */
export const plainName = (n: string) => n.replace(/\{\{\w+\}\}/g, "…");
export const askForTemplates = () => { asked = true; window.dispatchEvent(new Event(EVENT)); };
export function useTemplatesAsked(open: () => void) {
  useEffect(() => {
    const go = () => { asked = false; open(); };
    if (asked) go();
    window.addEventListener(EVENT, go);
    return () => window.removeEventListener(EVENT, go);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
}

/** The "From a template" list in the New goal form: pick one and the form fills in. */
export function TemplateList({ onPick }: { onPick: (t: GoalTemplate) => void }) {
  const [list, setList] = useState<GoalTemplate[] | null>(null);
  const [ask, askDialog] = useConfirmDelete();
  const [one] = useState(oneAtATime);
  const load = () => { api.listGoalTemplates().then(setList, reportError("Couldn't load the templates")); };
  useEffect(load, []);
  if (!list) return null;
  return (
    <ul aria-label="Templates" className="space-y-1.5 rounded-lg bg-[var(--color-panel)] p-1.5" data-testid="goal-template-list">
      {list.map((t) => (
        <li key={t.id} className="flex items-stretch gap-1.5">
          <button type="button" className="min-w-0 flex-1 rounded-md border border-[var(--color-border)] px-2.5 py-1.5 text-left hover:border-[var(--color-accent)] coarse:min-h-11 coarse:py-2.5" onClick={() => onPick(t)}>
            <span className="block truncate text-sm font-medium">{plainName(t.name)}</span>
            <span className="block truncate text-2xs text-[var(--color-text-muted)]">
              {t.kind === "code" ? "Code" : "Research or writing"}{t.items.length > 0 && ` · ${t.items.length} steps`}{t.blanks.length > 0 && ` · you fill in ${t.blanks.join(", ")}`}{templateHistory(t) && ` · ${templateHistory(t)}`}
            </span>
          </button>
          {t.builtin && (
            <button type="button" className={BTN} aria-label={`Copy template ${t.name}`} title="Make your own copy to change" onClick={() => void one(() => api.copyGoalTemplate(t.id, `${t.name} (copy)`).then(load, reportError("Couldn't copy the template")))}><Copy size={13} /> Copy</button>
          )}
          {!t.builtin && (
            <button type="button" className={BTN} aria-label={`Delete template ${t.name}`} onClick={() => void ask({ name: t.name, action: "Delete", detail: "Goals made from it stay." }).then((ok) => { if (ok) void api.deleteGoalTemplate(t.id).then(load, reportError("Couldn't delete the template")); })}><Trash2 size={13} /></button>
          )}
        </li>
      ))}
      {askDialog}
    </ul>
  );
}

export function TemplateToggle({ open, onClick }: { open: boolean; onClick: () => void }) {
  return <button type="button" className={BTN} aria-expanded={open} onClick={onClick}><LayoutTemplate size={13} /> From a template</button>;
}

/** "Save as template" on a goal's page. */
export function SaveAsTemplate({ goalId, title, hasFolder, open, setOpen }: { goalId: string; title: string; hasFolder: boolean; open: boolean; setOpen: (open: boolean) => void }) {
  const [name, setName] = useState(title);
  const [keep, setKeep] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState<string | null>(null);
  useEffect(() => { if (open) { setName(title); setSaved(null); } }, [open]); // each time it opens
  const [one] = useState(oneAtATime);
  const save = () => {
    setError(null);
    return api.saveGoalTemplate(goalId, name.trim(), keep).then((t) => { setOpen(false); setSaved(t.name); }, (e) => setError(plainError(e)));
  };
  return (
    <>
      {saved && <span role="status" className="self-center text-xs text-[var(--color-text-muted)]">Saved “{saved}”. Find it under New goal, From a template.</span>}
      {open && (
        <Modal onClose={() => setOpen(false)} header={<ModalTitle>Save as template</ModalTitle>} size="dialog" className="w-[25rem]">
          <form className="space-y-3 p-4" onSubmit={(e) => { e.preventDefault(); if (name.trim()) void one(save); }}>
            <label className="block text-xs text-[var(--color-text-muted)]">Name
              <input autoFocus className="mt-1 w-full rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1.5 text-sm text-[var(--color-text)] outline-none focus:border-[var(--color-accent)]" value={name} onChange={(e) => setName(e.target.value)} />
            </label>
            <p className="text-xs text-[var(--color-text-muted)]">Keeps the description, finish line, tests, spending limit, check-in time, workers, zones and the plan's step titles. Not the results, branches or chats. Write <code>{"{{name}}"}</code> in the text to leave a blank for next time.</p>
            {hasFolder && <label className="flex items-center gap-2 text-xs"><input type="checkbox" checked={keep} onChange={(e) => setKeep(e.target.checked)} /> Keep the folder</label>}
            {error && <p role="alert" className="text-xs text-[var(--color-danger-ink,#c33)]">{error}</p>}
            <div className="flex justify-end gap-2">
              <button type="button" onClick={() => setOpen(false)} className="rounded px-3 py-1.5 text-xs text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)]">Cancel</button>
              <button type="submit" disabled={!name.trim()} className="rounded border border-[var(--color-border)] px-3 py-1.5 text-xs hover:border-[var(--color-accent)] disabled:opacity-50">Save</button>
            </div>
          </form>
        </Modal>
      )}
    </>
  );
}
