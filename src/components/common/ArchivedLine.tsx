import { Archive } from "lucide-react";

/** The slim pill on an archived chat or project: what it is, and the way back. */
export function ArchivedLine({ onBack, className = "mx-auto mb-2" }: { onBack: () => void; className?: string }) {
  return (
    <div data-testid="archived-line" className={`flex w-fit max-w-full items-center gap-2 rounded-full border border-[var(--color-border)] bg-[var(--color-panel)] py-0.5 pl-3 pr-1 text-2xs leading-relaxed text-[var(--color-text-muted)] ${className}`}>
      <Archive size={11} aria-hidden className="shrink-0" />
      <span>Archived</span>
      <button type="button" onClick={onBack} className="rounded-full px-2 py-0.5 font-medium text-[var(--color-accent)] hover:bg-[var(--color-panel-hover)] coarse:min-h-11 coarse:px-3">Bring back</button>
    </div>
  );
}
