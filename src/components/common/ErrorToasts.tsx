import { useEffect, useState } from "react";
import { AlertCircle, X } from "lucide-react";
import { useReported, type Reported } from "@/lib/reportError";
import { lastPress } from "@/lib/keyboard";
import { useIsNarrow } from "@/lib/useIsNarrow";
import { useApp } from "@/store/app";
import { ErrorNote } from "@/components/common/ErrorNote";
import { CHROME_QUIET } from "@/lib/chrome";

/** Where `reportError` failures appear: at the right, above modals, high enough to leave a chat's Send and a board's bars
 *  alone. On a phone, under the tabs. With a phone's `drawer` out they stand in it, above its places: its list gives way,
 *  and New chat stays in reach. Not under a dialog opened over it, such as Settings. */
export function ErrorToasts({ drawer = false }: { drawer?: boolean }) {
  const items = useReported((s) => s.items), out = useApp((s) => s.sidebarOpen), covered = useReported((s) => s.dialogs > 0), narrow = useIsNarrow();
  if (items.length === 0 || (narrow && out && !covered) !== drawer) return null;
  return (
    <div className={drawer ? "flex shrink-0 flex-col gap-2 p-2" : "pointer-events-none fixed bottom-32 right-4 narrow:bottom-auto narrow:top-[min(max(5.25rem,var(--mz-bars,0px)+3rem),100dvh-9rem)] z-[61] flex w-[22.5rem] max-w-[calc(100vw-32px)] flex-col gap-2"}>
      {items.map((item) => <Toast key={item.id} item={item} />)}
    </div>
  );
}

function Toast({ item }: { item: Reported }) {
  const dismiss = useReported((s) => s.dismiss);
  // Gone after ten seconds, unless the pointer is on it — someone reading the
  // details should not have them pulled away mid-sentence. By keyboard, Undo takes longer to get to (F6).
  const [ms] = useState(() => (item.undo && lastPress.key ? 30_000 : 10_000));
  const [held, setHeld] = useState(false);
  useEffect(() => {
    const wait = Math.min(held ? Infinity : ms, item.until ? item.until - Date.now() : Infinity);
    if (wait === Infinity) return;
    const t = setTimeout(() => dismiss(item.id), wait);
    return () => clearTimeout(t);
  }, [held, item.id, item.until, dismiss, ms]);

  if (item.undo) {
    const { undo } = item;
    return (
      <div
        // Read out by the Announcer.
        role="group"
        aria-label="Undo"
        data-testid="undo-notice"
        data-notice=""
        onFocus={() => setHeld(true)}
        onBlur={() => setHeld(false)}
        onMouseEnter={() => setHeld(true)}
        onMouseLeave={() => setHeld(false)}
        className="pointer-events-auto flex items-center gap-2 rounded-lg border border-[var(--color-border)] bg-[var(--color-panel)] py-2 pl-3 pr-2 text-xs shadow-lg"
      >
        <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">{item.context}</span>
        <button type="button" onClick={() => { dismiss(item.id); undo(); }} className="shrink-0 rounded px-2 py-1 font-medium text-[var(--color-accent)] hover:bg-[var(--color-panel-hover)] coarse:min-h-11 coarse:px-3">Undo</button>
        <button type="button" onClick={() => dismiss(item.id)} aria-label="Dismiss" className={`shrink-0 rounded p-1 coarse:min-h-11 coarse:min-w-11 ${CHROME_QUIET}`}>
          <X size={13} />
        </button>
      </div>
    );
  }

  return (
    <div
      role="alert"
      onFocus={() => setHeld(true)}
      onBlur={() => setHeld(false)}
      onMouseEnter={() => setHeld(true)}
      onMouseLeave={() => setHeld(false)}
      className="pointer-events-auto flex items-start gap-2 rounded-lg border border-[var(--color-danger)]/40 bg-[var(--color-panel)] p-3 shadow-lg"
    >
      <AlertCircle size={15} className="mt-px shrink-0 text-[var(--color-danger-ink)]" />
      <ErrorNote error={item.error} context={item.context} className="min-w-0 flex-1 text-xs text-[var(--color-danger-ink)]" />
      {/* A finger's 44 px lies over the card's own edge, so a one-line notice stays one line tall. */}
      <button onClick={() => dismiss(item.id)} aria-label="Dismiss" className={`shrink-0 rounded p-0.5 coarse:-my-3.5 coarse:-mr-3 coarse:grid coarse:place-items-center ${CHROME_QUIET}`}>
        <X size={13} />
      </button>
    </div>
  );
}
