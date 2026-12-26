import { useEffect, useState } from "react";
import { Bell, X } from "lucide-react";
import * as api from "@/lib/tauri";
import { notifyWaiting } from "@/lib/notify";
import { openBoard } from "@/components/Sidebar/BoardList";
import { reportError } from "@/lib/reportError";
import { goneIsDone } from "@/lib/goneIsDone";
import { onConnectionChange } from "@/lib/remote/transport";

type Fired = { id: string; title: string; body: string; boardId: string | null; notebookId: string | null };

/** A reminder that comes due (a notebook's to-do, docs/NOTEBOOK.md): a notification when the window is out of sight, and a card here until it is dealt with. */
export function ReminderToasts() {
  const [items, setItems] = useState<Fired[]>([]);
  const [all, setAll] = useState(false); // a phone shows the first, and the rest when asked: three cards covered its chat
  useEffect(() => {
    const off = api.onReminderFired((r) => {
      setItems((l) => (l.some((x) => x.id === r.id) ? l : [...l, r]));
      void notifyWaiting(`Reminder: ${r.title}`, r.body);
    });
    return () => void off.then((f) => f());
  }, []);
  // Marked done, moved or deleted elsewhere: nothing is due any more, and the card goes.
  useEffect(() => {
    if (!items.length) return;
    const look = () => void api.listReminders().then((all) => {
      const due = new Set(all.filter((r) => !r.done && r.firedAt !== null).map((r) => r.id));
      setItems((l) => l.filter((x) => due.has(x.id)));
    }).catch(() => {}); // it stays until the next word of them
    const off = api.onRemindersChanged(look), back = onConnectionChange((s) => { if (s === "live") look(); }); // it was away
    return () => { back(); void off.then((f) => f()); };
  }, [items.length]);
  useEffect(() => { if (items.length < 2) setAll(false); }, [items.length]);
  if (!items.length) return null;
  const drop = (id: string) => setItems((l) => l.filter((x) => x.id !== id));
  // The card goes once it is saved: one that failed would have been a to-do nobody hears of again.
  const settle = (id: string, patch: Parameters<typeof api.updateReminder>[1], failed: string) => void goneIsDone(api.updateReminder(id, patch)).then(() => drop(id), reportError(failed));
  return (
    <div className="pointer-events-none fixed bottom-[4.5rem] left-4 narrow:bottom-auto narrow:top-[max(5.25rem,var(--mz-bars,0px)+3rem)] z-[60] flex w-[21.25rem] max-w-[calc(100vw-32px)] flex-col gap-2 narrow:max-h-[60dvh] narrow:overflow-y-auto">
      {items.map((r, i) => (
        <div key={r.id} role="alert" aria-label={`Reminder: ${r.title}`} className={`pointer-events-auto flex shrink-0 ${i && !all ? "narrow:hidden" : ""} gap-2 rounded-lg border border-[var(--color-border)] bg-[var(--color-panel)] p-3 text-sm shadow-lg`}>
          <Bell size={16} className="mt-0.5 shrink-0 text-[var(--color-accent)]" />
          <div className="min-w-0 flex-1">
            <p className="font-medium">{r.title}</p>
            {r.body && <p className="text-xs text-[var(--color-text-muted)]">{r.body}</p>}
            <div className="mt-2 flex gap-1.5 text-xs">
              <button type="button" onClick={() => settle(r.id, { done: true }, "Couldn't mark it done")} className="mz-hit rounded bg-[var(--color-accent-fill)] px-2 py-0.5 text-[var(--color-on-accent)]">Done</button>
              <button type="button" onClick={() => settle(r.id, { dueAt: Date.now() + 3_600_000 }, "Couldn't snooze it")} className="mz-hit rounded border border-[var(--color-border)] px-2 py-0.5">In an hour</button>
              {r.boardId && <button type="button" onClick={() => { openBoard(r.boardId!, r.notebookId && `nb:${r.notebookId}:`); drop(r.id); }} className="mz-hit rounded border border-[var(--color-border)] px-2 py-0.5">Open the board</button>}
            </div>
          </div>
          <button type="button" aria-label="Dismiss" onClick={() => drop(r.id)} className="mz-hit self-start text-[var(--color-text-muted)] coarse:-my-1 coarse:-mr-3 coarse:px-3.5 coarse:py-1 hover:text-[var(--color-text)]"><X size={14} /></button>
        </div>
      ))}
      {items.length > 1 && (
        <button type="button" aria-expanded={all} onClick={() => setAll(!all)} className="pointer-events-auto hidden min-h-11 shrink-0 self-start rounded-full border border-[var(--color-border)] bg-[var(--color-panel)] px-4 text-xs font-medium shadow-lg narrow:block">
          {all ? "Show one" : `${items.length - 1} more ${items.length === 2 ? "reminder" : "reminders"}`}
        </button>
      )}
    </div>
  );
}
