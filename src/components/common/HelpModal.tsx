import { useEffect, useState } from "react";
import { Search } from "lucide-react";
import { Modal, ModalTitle } from "./Modal";
import { HELP_TOPICS, searchHelp } from "@/lib/help";

/** The in-app help: short topics, searchable, one list on a phone and a list beside the text on a wide window. */
export function HelpModal({ topic, onClose }: { topic: string | null; onClose: () => void }) {
  const [query, setQuery] = useState("");
  const [open, setOpen] = useState<string | null>(topic);
  const shown = searchHelp(query);
  // A topic opened from elsewhere (a Try-it, a "?") can sit below the fold of the list.
  useEffect(() => { if (topic) document.getElementById(`help-${topic}`)?.scrollIntoView({ block: "nearest" }); }, [topic]);
  return (
    <Modal onClose={onClose} header={<ModalTitle>Help</ModalTitle>} size="dialog" className="h-[600px] w-[560px]">
      <div className="flex min-h-0 flex-1 flex-col">
        <label className="mx-4 mt-3 flex shrink-0 items-center gap-2 rounded-md border border-[var(--color-border)] px-2.5">
          <Search size={14} className="text-[var(--color-text-muted)]" />
          <input
            value={query}
            onChange={(e) => { setQuery(e.target.value); setOpen(null); }}
            placeholder="Search help"
            aria-label="Search help"
            className="h-9 min-w-0 flex-1 bg-transparent text-sm outline-none"
          />
        </label>
        <div className="min-h-0 flex-1 overflow-y-auto px-4 py-3">
          {shown.length === 0 && <p className="text-sm text-[var(--color-text-muted)]">Nothing matches "{query}".</p>}
          <div className="flex flex-col gap-2">
            {shown.map((t) => (
              <section key={t.id} id={`help-${t.id}`} className="rounded-lg border border-[var(--color-border)]">
                <button
                  onClick={() => setOpen(open === t.id ? null : t.id)}
                  aria-expanded={open === t.id || !!query}
                  className="mz-tap flex w-full items-center justify-between px-3 py-2 text-left text-sm font-medium"
                >
                  {t.title}
                  <span className="text-[var(--color-text-muted)]">{open === t.id || query ? "–" : "+"}</span>
                </button>
                {(open === t.id || !!query) && (
                  <div className="whitespace-pre-line px-3 pb-3 text-[13px] leading-relaxed text-[var(--color-text-muted)]">{t.body}</div>
                )}
              </section>
            ))}
          </div>
        </div>
      </div>
    </Modal>
  );
}

/** A small "?" beside a setting's heading that opens the help at that topic. */
export function HelpLink({ topic, openHelp }: { topic: string; openHelp: (t: string) => void }) {
  const title = HELP_TOPICS.find((t) => t.id === topic)?.title ?? "Help";
  return (
    <button
      type="button"
      onClick={() => openHelp(topic)}
      aria-label={`Help: ${title}`}
      title={`Help: ${title}`}
      className="ml-1.5 inline-flex h-5 w-5 items-center justify-center rounded-full border border-[var(--color-border)] align-middle text-[11px] font-normal text-[var(--color-text-muted)] hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] coarse:h-7 coarse:w-7"
    >
      ?
    </button>
  );
}
