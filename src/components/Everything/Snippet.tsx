import { mailSnippet } from "@/lib/mailSnippet";

/** A result's snippet; an email's starts at its body, with sender and subject as a small meta line. */
export function Snippet({ text, className = "" }: { text: string; className?: string }) {
  const m = mailSnippet(text);
  return (
    <>
      {m && <div className={`${className} truncate text-[11px] text-[var(--color-text-muted)]`}>{m.from} · {m.subject || "(no subject)"}</div>}
      <div className={`${m ? "" : className} line-clamp-2 text-xs text-[var(--color-text-muted)]`}>{m ? m.body : text}</div>
    </>
  );
}
