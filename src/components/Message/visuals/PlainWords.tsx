import { useId, useState } from "react";
import type { AppWords } from "./families";
import { WholeText } from "./WholeText";

/** What a change to the app would do, under its title: the rest in plain words, then a mark for the fields those don't say, one press
 *  from the call itself. A call with no words of its own shows itself. */
export function PlainWords({ words, call, className = "" }: { words: AppWords; call: string; className?: string }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const shown = open || words.whole;
  return (
    <div data-testid="plain-words" className="text-sm leading-relaxed [overflow-wrap:anywhere]">
      {words.line && <p>{words.line}</p>}
      {!words.whole && (
        <div className="mt-1.5 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs">
          {words.left.length > 0 && (
            <span data-testid="not-said" className="rounded-md border border-[var(--color-notice)]/50 bg-[var(--color-notice)]/10 px-2 py-1 text-[var(--color-text)]">
              Also sent, not described here: {words.left.join(", ")}
            </span>
          )}
          <button
            onClick={() => setOpen((v) => !v)}
            aria-expanded={open}
            aria-controls={open ? id : undefined}
            className="rounded-lg py-1 text-[var(--color-text-muted)] underline underline-offset-2 hover:text-[var(--color-text)] coarse:min-h-11"
          >
            {open ? "Hide" : "Show"} everything it sends
          </button>
        </div>
      )}
      {shown && <div id={id} className="mt-1.5"><WholeText testid="approval-call" text={call} className={`text-xs ${className}`} /></div>}
    </div>
  );
}
