import { useLayoutEffect, useRef, useState } from "react";

/** Grey help or description text held to two lines; "More" opens the rest in place (and the whole text is the
 *  hover title), shown only when something is actually cut. */
export function ClampText({ text, className = "" }: { text: string; className?: string }) {
  const ref = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [cut, setCut] = useState(false);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || open) return;
    const measure = () => setCut(el.scrollHeight > el.clientHeight + 1);
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, [text, open]);
  return (
    <div className={className}>
      <div ref={ref} title={cut && !open ? text : undefined} className={open ? "whitespace-pre-line" : "line-clamp-2"}>{text}</div>
      {(cut || open) && (
        <button type="button" onClick={(e) => { e.stopPropagation(); setOpen((o) => !o); }} aria-expanded={open}
          className="mt-0.5 rounded-sm text-2xs font-medium text-[var(--color-accent-ink)] hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-accent)]">
          {open ? "Less" : "More"}
        </button>
      )}
    </div>
  );
}

/** The rest of a piece of help text, behind a "More" that opens it in place. */
export function More({ children, className = "" }: { children: React.ReactNode; className?: string }) {
  return (
    <details className={`group text-xs text-[var(--color-text-muted)] ${className}`}>
      <summary className="w-fit cursor-pointer list-none coarse:flex coarse:min-h-11 coarse:min-w-11 coarse:items-center coarse:-my-2.5 rounded-sm text-2xs font-medium text-[var(--color-accent-ink)] hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-accent)] [&::-webkit-details-marker]:hidden">
        <span className="group-open:hidden">More</span><span className="hidden group-open:inline">Less</span>
      </summary>
      <div className="mt-1">{children}</div>
    </details>
  );
}
