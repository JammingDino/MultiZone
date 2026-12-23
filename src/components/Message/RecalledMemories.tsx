import { useState } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import { useRows } from "@/lib/paneChat";
import { listMemories } from "@/lib/tauri";
import type { Memory } from "@/lib/types";
import { reportError } from "@/lib/reportError";

/** "Used 2 memories" under an answer: those recalled for it. Pinned ones go with every turn and are not counted. */
export function RecalledMemories({ chatId, messageIds }: { chatId: string; messageIds: string[] }) {
  const stored = useRows(chatId, (rows) => rows?.find((m) => m.recalledMemories && messageIds.includes(m.id))?.recalledMemories);
  const [open, setOpen] = useState(false);
  // Read on opening, so an edit or a delete since shows.
  const [all, setAll] = useState<Memory[] | null>(null);
  if (!stored) return null;
  const ids = JSON.parse(stored) as string[];

  function toggle() {
    if (!open) listMemories().then(setAll, reportError("Couldn't read the memories"));
    setOpen(!open);
  }

  return (
    <div className="mt-1 text-xs" data-testid="recalled-memories">
      <button onClick={toggle} aria-expanded={open} className="flex items-center gap-1.5 px-1.5 coarse:min-h-11 text-[var(--color-text-muted)] hover:text-[var(--color-text)]">
        {open ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
        Used {ids.length} {ids.length === 1 ? "memory" : "memories"}
      </button>
      {open && all && (
        <ul className="mt-1 divide-y divide-[var(--color-border)] rounded-md border border-[var(--color-border)] bg-[var(--color-panel)]">
          {ids.map((id) => {
            const memory = all.find((m) => m.id === id);
            return (
              <li key={id}>
                {memory ? (
                  <button
                    onClick={() => void import("@/components/Settings/SettingsSearch").then((m) => m.openMemory(id))}
                    className="w-full px-3 py-1.5 text-left coarse:min-h-11 break-words hover:bg-[var(--color-panel-hover)]"
                  >
                    {memory.content}
                  </button>
                ) : (
                  <p className="px-3 py-1.5 italic text-[var(--color-text-muted)]">A memory deleted since</p>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
