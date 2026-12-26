import { useLayoutEffect, useRef, useState, type ReactNode } from "react";

import { orderedPieces } from "@/lib/scripts";
/** A box that scrolls when what is in it is long, and says so: a cut-off end is where a second command would hide. */
export function ScrollBox({ className = "", testid, children }: { className?: string; testid?: string; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const inner = useRef<HTMLDivElement>(null);
  const [below, setBelow] = useState(0);
  const measure = () => {
    const e = box.current;
    if (e) setBelow(Math.max(0, Math.ceil((e.scrollHeight - e.scrollTop - e.clientHeight - 6) / (1.125 * parseFloat(getComputedStyle(document.documentElement).fontSize)))));
  };
  useLayoutEffect(() => {
    measure();
    const seen = new ResizeObserver(measure);
    for (const e of [box.current, inner.current]) if (e) seen.observe(e);
    return () => seen.disconnect();
  }, []);
  return (
    <>
      <div ref={box} onScroll={measure} tabIndex={below > 0 ? 0 : undefined} data-testid={testid} className={`overflow-y-auto ${below > 0 ? "[mask-image:linear-gradient(#000_calc(100%-min(1.75rem,25%)),transparent)]" : ""} ${className}`}>
        <div ref={inner}>{children}</div>
      </div>
      {below > 0 && <p data-testid="more-below" className="mt-1 text-xs text-[var(--color-text-muted)]">{below === 1 ? "1 more line" : `${below} more lines`} below: scroll to read it all.</p>}
    </>
  );
}

/** A command or path, its words in the order typed; copying it adds nothing. */
export function Ordered({ text }: { text: string }) {
  return <>{orderedPieces(text).map((s, i) => (i % 2 ? <bdi key={i}>{s}</bdi> : s))}</>;
}

/** What is being approved, whole. The marks `inOrder` put round a name are the app's own (`plainly` spells out any other): here
 *  they become an element, so that a command copied from the card holds nothing that can't be seen. */
export function WholeText({ text, className = "", testid, command }: { text: string; className?: string; testid?: string; command?: boolean }) {
  return (
    <ScrollBox testid={testid} className={`rounded bg-[var(--color-bg)] ${className}`}>
      <pre className="whitespace-pre-wrap px-2 py-1.5 font-mono leading-relaxed [overflow-wrap:anywhere]">{command ? <Ordered text={text} /> : text.split(/\u2068([^\u2069]*)\u2069/).map((s, i) => (i % 2 ? <bdi key={i}>{s}</bdi> : s))}</pre>
    </ScrollBox>
  );
}
