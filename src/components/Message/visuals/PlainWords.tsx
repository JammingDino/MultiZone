import { useEffect, useId, useRef, useState } from "react";
import { ChevronDown } from "lucide-react";
import { useApp } from "@/store/app";
import { fieldName, isLong, plainly, wordLines, type AppWords, type SentField } from "./families";
import { ScrollBox } from "./WholeText";

import { isolated } from "@/lib/scripts";
/** What a change to the app would do, under its title: the rest in plain words, then a mark for the fields those don't say, one press
 *  from the call itself. A call with no words of its own shows itself. */
export function PlainWords({ words, sent, className = "" }: { words: AppWords; sent: { to: string; fields: SentField[] }; className?: string }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const all = useRef<HTMLDivElement>(null);
  // On a phone the card's own box is short: opened below its edge, there was nothing to see.
  useEffect(() => { if (open) all.current?.scrollIntoView({ block: "nearest" }); }, [open]);
  const shown = open || words.whole;
  return (
    <div data-testid="plain-words" className="[overflow-wrap:anywhere]">
      {words.line && (words.whole
        ? <p className="text-[0.8125rem] leading-snug text-[var(--color-text-muted)]">{words.line}</p>
        : <div className="space-y-1 leading-snug">{wordLines(words.line).map((s, i) => <p key={i}>{s}</p>)}</div>)}
      {!words.whole && (
        // Room for the finger's reach past the button, or a box that has it last says there is a line below.
        <div className="mt-2 flex flex-wrap items-center gap-2 text-xs coarse:pb-2.5">
          {words.left.length > 0 && (
            <span data-testid="not-said" className="rounded-md border border-[var(--color-notice)]/50 bg-[var(--color-notice)]/10 px-2 py-1 text-[var(--color-text)]">
              Not said in full above: {words.left.map((k) => (/^[a-z]\w*$/.test(k) ? fieldName(k) : k)).join(", ")}
            </span>
          )}
          <button
            onClick={() => setOpen((v) => !v)}
            aria-expanded={open}
            aria-controls={open ? id : undefined}
            className="mz-hit flex items-center gap-1 rounded-lg border border-[var(--color-border)] py-1 pl-2.5 pr-1.5 text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
          >
            {open ? "Hide" : "Show"} everything it sends
            <ChevronDown size={14} className={`transition-transform ${open ? "rotate-180" : ""}`} />
          </button>
        </div>
      )}
      {shown && <div ref={all} id={id} className="mt-2"><Sent {...sent} className={className} /></div>}
    </div>
  );
}

/** Everything a call sends, whole: where it goes, then a field to a row. An id the app knows has its name beside it. */
function Sent({ to, fields, className }: { to: string; fields: SentField[]; className: string }) {
  const zones = useApp((s) => s.zones), providers = useApp((s) => s.providers), projects = useApp((s) => s.projects);
  const nameOf = (id: string) => { const n = [...zones, ...providers, ...projects].find((x) => x.id === id)?.name; return n ? `“${isolated(plainly(n))}”` : ""; };
  const named = to.split(/[/?&= ]/).map(nameOf).filter(Boolean).join(", ");
  return (
    <ScrollBox testid="approval-call" className={`rounded-lg bg-[var(--color-bg)] ${className}`}>
      <dl className="divide-y divide-[var(--color-border)]/60 px-3 py-1 text-[0.8125rem] leading-snug [&>div]:py-1.5">
        {to && <div><dt className="sr-only">Sent to</dt><dd className="font-mono text-xs text-[var(--color-text-muted)]">{to}{named && <span className="font-sans text-[var(--color-text)]"> {named}</span>}</dd></div>}
        {fields.map((f) => {
          const known = f.code ? "" : nameOf(f.value);
          return (
            <div key={f.name} className={isLong(f) && !known ? "" : "flex flex-wrap items-baseline gap-x-4 narrow:justify-between"}>
              <dt className="min-w-32 text-xs text-[var(--color-text-muted)] narrow:min-w-0">{f.name}</dt>
              {known && <dd>{known}</dd>}
              <dd className={`whitespace-pre-wrap ${known ? "basis-full text-xs text-[var(--color-text-muted)]" : ""} ${f.code || known ? "font-mono" : ""}`}>{f.value}</dd>
            </div>
          );
        })}
      </dl>
    </ScrollBox>
  );
}
