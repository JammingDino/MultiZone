import { useLayoutEffect, useRef, useState } from "react";

/** What is being approved, in a box that scrolls when it is long, and says so: a cut-off end is where a second command would hide. */
export function WholeText({ text, className = "", testid }: { text: string; className?: string; testid?: string }) {
  const box = useRef<HTMLPreElement>(null);
  const [below, setBelow] = useState(0);
  const measure = () => {
    const e = box.current;
    if (e) setBelow(Math.ceil((e.scrollHeight - e.scrollTop - e.clientHeight - 4) / (parseFloat(getComputedStyle(e).lineHeight) || 16)));
  };
  useLayoutEffect(() => {
    measure();
    if (!box.current) return;
    const seen = new ResizeObserver(measure);
    seen.observe(box.current);
    return () => seen.disconnect();
  }, [text]);
  return (
    <>
      <pre
        ref={box}
        onScroll={measure}
        tabIndex={below > 0 ? 0 : undefined}
        data-testid={testid}
        className={`overflow-y-auto whitespace-pre-wrap rounded bg-[var(--color-bg)] px-2 py-1.5 font-mono leading-relaxed [overflow-wrap:anywhere] ${className}`}
      >
        {text}
      </pre>
      {below > 0 && <p className="mt-0.5 text-2xs text-[var(--color-text-muted)]">{below === 1 ? "1 more line" : `${below} more lines`} below: scroll to read it all.</p>}
    </>
  );
}
