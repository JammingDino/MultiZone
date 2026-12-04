import { codeSpans } from "@/lib/codeSpans";

/** One-line text with its `backticked` words as code (plan titles, step names). */
export function CodeSpans({ text }: { text: string }) {
  return (
    <>
      {codeSpans(text).map((part, i) =>
        i % 2 ? (
          <code key={i} className="rounded bg-[var(--color-bg)]/60 px-1 font-mono text-[0.92em]">
            {part}
          </code>
        ) : (
          part
        ),
      )}
    </>
  );
}
