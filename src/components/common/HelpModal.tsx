import { useEffect, useState } from "react";
import { ChevronRight, Search } from "lucide-react";
import { EmptyState } from "./EmptyState";
import { Modal, ModalTitle } from "./Modal";
import { HELP_TOPICS, helpLine, searchHelp } from "@/lib/help";

/** The in-app help: short topics, searchable, one list on a phone and a list beside the text on a wide window. */
export function HelpModal({ topic, onClose }: { topic: string | null; onClose: () => void }) {
  const [query, setQuery] = useState("");
  const [open, setOpen] = useState<string | null>(topic);
  const shown = searchHelp(query);
  // A topic opened from elsewhere (a Try-it, a "?") can sit below the fold of the list.
  useEffect(() => { if (topic) document.getElementById(`help-${topic}`)?.scrollIntoView({ block: "nearest" }); }, [topic]);
  // On a phone the sheet keeps its height, or the box you type in would move with every letter.
  return (
    <Modal onClose={onClose} header={<ModalTitle>Help</ModalTitle>} size="dialog" className="mz-help h-[min(52rem,86vh)] w-[35rem] narrow:min-h-[92%]">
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
        <div className="mz-fade-end min-h-0 flex-1 overflow-y-auto px-4 pt-3">
          {shown.length === 0 && <EmptyState icon={<Search size={16} />} title="Nothing matches">Try another word, or fewer of them.</EmptyState>}
          {/* One grouped list (polish round 2), not a stack of boxes; the chevron turns as a chat's steps do. */}
          <div data-ring-in="" className={`flex flex-col divide-y divide-[var(--color-border)] overflow-hidden rounded-lg border border-[var(--color-border)] ${shown.length ? "" : "hidden"}`}>
            {shown.map((t) => {
              const isOpen = open === t.id || (shown.length === 1 && open === null); // the only match opens itself
              return (
              <section key={t.id} id={`help-${t.id}`}>
                <button
                  onClick={() => setOpen(isOpen ? "" : t.id)}
                  aria-expanded={isOpen}
                  className="mz-tap flex w-full items-center justify-between gap-3 px-3 py-2.5 text-left text-sm font-medium transition-colors hover:bg-[var(--color-panel-hover)]"
                >
                  <span className="min-w-0">
                    {t.title}
                    {query.trim() && !isOpen && <span className="mt-0.5 line-clamp-2 text-[0.8125rem] font-normal text-[var(--color-text-muted)]">{helpLine(t, query).map((s, i) => (i % 2 ? <mark key={i} className="mz-ev-mark">{s}</mark> : s))}</span>}
                  </span>
                  <ChevronRight size={14} className={`shrink-0 text-[var(--color-text-muted)] transition-transform duration-150 ${isOpen ? "rotate-90" : ""}`} />
                </button>
                {isOpen && (
                  <div className="whitespace-pre-line px-3 pb-3 text-[0.8125rem] leading-relaxed text-[var(--color-text-muted)]">{t.body.split("**").map((part, i) => (i % 2 ? <b key={i} className="font-medium text-[var(--color-text)]">{part}</b> : part))}</div>
                )}
              </section>
              );
            })}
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
      className="mz-hit ml-1.5 inline-flex h-5 w-5 items-center justify-center rounded-full border border-[var(--color-border)] align-middle text-2xs font-normal text-[var(--color-text-muted)] hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] coarse:h-7 coarse:w-7"
    >
      ?
    </button>
  );
}
