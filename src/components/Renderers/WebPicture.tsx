/** The quiet box where something from the web would be, until it is asked for. */
import { ImageOff } from "lucide-react";

export function HeldBack({ what, onShow, onAlways }: { what: string; onShow?: () => void; onAlways?: () => void }) {
  // The box can sit inside a link: a press here is not a press on the link.
  const press = (f: () => void) => (e: React.MouseEvent) => { e.preventDefault(); e.stopPropagation(); f(); };
  const button = "min-h-7 rounded border border-[var(--color-border)] px-2 text-[var(--color-text)] hover:bg-[var(--color-panel-hover)]";
  return (
    <span className="inline-flex max-w-full flex-wrap items-center gap-2 rounded-md border border-[var(--color-border)] px-2 py-1 align-middle text-xs text-[var(--color-text-muted)]" data-held-back>
      <ImageOff size={13} className="shrink-0" aria-hidden />
      <span className="min-w-0 break-words">{what}</span>
      {onShow && <button type="button" className={button} onClick={press(onShow)}>Show</button>}
      {onAlways && <button type="button" className={button} onClick={press(onAlways)}>Always show from this site</button>}
    </span>
  );
}
