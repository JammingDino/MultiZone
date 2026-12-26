import { problemOf } from "@/lib/connect";

/** A connection that failed: what went wrong, what to do, and the raw words one click away. */
export function ProblemNote({ raw, noKey }: { raw: string; noKey?: boolean }) {
  const p = problemOf(raw, noKey);
  return (
    <div role="alert" className="my-2 rounded border border-red-600/40 bg-red-600/10 px-3 py-2 text-xs" data-problem>
      <div className="font-medium text-red-500">{p.text}</div>
      <div className="mt-0.5">{p.fix}</div>
      <details className="mt-1 text-2xs text-[var(--color-text-muted)]">
        <summary className="cursor-pointer coarse:py-2">Details</summary>
        <div className="mt-1 max-h-32 overflow-auto whitespace-pre-wrap break-words font-mono">{raw}</div>
      </details>
    </div>
  );
}
