import { mailSnippet } from "@/lib/mailSnippet";

/** `text` with the words that matched marked. */
export function Marked({ text, marks }: { text: string; marks?: string[] }) {
  if (!marks?.length) return <>{text}</>;
  const words = new Set(marks.map((m) => m.toLowerCase()));
  return <>{text.split(/([\p{L}\p{N}]+)/u).map((w, i) => (i % 2 && words.has(w.toLowerCase()) ? <mark key={i} className="mz-ev-mark">{w}</mark> : w))}</>;
}

/** A result's line or two; an email's starts at its body, with who sent it first. */
export function Snippet({ text, marks, className = "" }: { text: string; marks?: string[]; className?: string }) {
  const m = mailSnippet(text);
  const body = m ? m.body : text;
  if (!m && !body) return null;
  return (
    <span className={`line-clamp-2 text-[var(--color-text-muted)] [overflow-wrap:anywhere] ${className}`}>
      {m && <span className="text-[var(--color-text)]">{m.from.replace(/\s*<[^>]*>/, "")}{body ? ": " : ""}</span>}
      <Marked text={body} marks={marks} />
    </span>
  );
}
