import { useState } from "react";
import { friendlyError, midLine, rawError, saidFallback } from "@/lib/errors";

/**
 * An error, worded for the person reading it.
 *
 * Takes whatever the catch caught — an Error, a backend string, a message the
 * component wrote itself — and shows `friendlyError`'s reading of it. When
 * that reading is not the raw text, the raw text is one click away: it is what
 * goes in a bug report. `className` is the caller's box; each panel keeps its
 * own look. `context` names what was being done ("Couldn't save the provider").
 * `onRetry` reads again, where the note stands in place of what couldn't be read.
 */
export function ErrorNote({
  error,
  context,
  className = "text-xs text-[var(--color-danger-ink)]",
  onRetry,
  said,
}: {
  error: unknown;
  context?: string;
  className?: string;
  onRetry?: () => void;
  /** Where nothing recognises it, quote the message inside a provider's reply. */
  said?: boolean;
}) {
  const [open, setOpen] = useState(false);
  if (error == null || error === "") return null;

  const f = friendlyError(error, said ? saidFallback(rawError(error)) : undefined);
  const headline = context ? `${context}: ${midLine(f.headline)}` : f.headline;
  const translated = !f.raw.toLowerCase().endsWith(f.headline.toLowerCase());

  return (
    <div role="alert" className={className}>
      <span className="font-medium">{headline}</span>
      {f.hint && <span className="opacity-80"> — {f.hint}</span>}
      {translated && (
        <button
          type="button"
          onClick={() => setOpen((v) => !v)}
          className="mz-hit ml-1.5 underline decoration-dotted opacity-70 hover:opacity-100"
        >
          {open ? "Hide details" : "Details"}
        </button>
      )}
      {onRetry && (
        <button type="button" onClick={onRetry} className="ml-3 font-medium text-[var(--color-accent)] hover:underline coarse:min-h-11">
          Try again
        </button>
      )}
      {open && (
        <pre className="mt-1.5 max-h-40 overflow-auto whitespace-pre-wrap break-all font-mono text-2xs opacity-80">
          {f.raw}
        </pre>
      )}
    </div>
  );
}
