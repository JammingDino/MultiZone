import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { Ordered } from "@/components/Message/visuals/WholeText";
import { plainly } from "@/components/Message/visuals/families";
import { eachShown, firstOf, type ItemText } from "@/lib/itemTexts";

/** How much of a closed text is drawn: more than its box holds. */
const FIRST = 4000;
/** How much of an opened one is drawn at once; "Show more" draws four times that, and so on to the end. */
const AT_ONCE = 100_000;

/**
 * Someone else's words, to be read before they go in: closed until "Show all", then whole on the page. A text is only
 * drawn once opened, and what doesn't show, or turns the text round it, is spelled out.
 *
 * Closed it shows `line` (one line of it, or with `about` a line that is not its own words), or nothing where the lines of
 * `shown` are on the page already, else the first lines of the first text. `onCut` hears whether there is more than what shows.
 */
export function LongText({ name, texts, line, about, shown, command, onCut }: {
  name: string; texts: ItemText[]; line?: string; about?: boolean; shown?: string[]; command?: boolean; onCut?: (cut: boolean) => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  /** Characters drawn; 0 is closed. */
  const [most, setMost] = useState(0);
  const all = most > 0;
  const [narrow, setNarrow] = useState(false);
  const lines = line === undefined && shown === undefined;
  const said = lines ? texts[0]?.text.slice(0, FIRST) ?? "" : line ?? "";
  const more = useMemo(() => lines ? texts.length > 1 || (texts[0]?.text.length ?? 0) > FIRST : (!!about && texts.length > 0) || !eachShown(texts, line !== undefined ? [line] : shown ?? []), [lines, texts, about, line, shown]);
  useLayoutEffect(() => {
    const e = box.current;
    if (!e) return;
    const look = () => setNarrow(e.scrollHeight > e.clientHeight + 1 || e.scrollWidth > e.clientWidth + 1);
    look();
    const seen = new ResizeObserver(look);
    for (const x of [e, e.firstElementChild]) if (x) seen.observe(x);
    return () => seen.disconnect();
  }, [all, said]);
  const left = useMemo(() => texts.reduce((n, t) => n + t.name.length + t.text.length, 0), [texts]) - most;
  const drawn = useMemo(() => firstOf(texts, most), [texts, most]);
  const cut = all ? left > 0 : more || narrow;
  useLayoutEffect(() => onCut?.(cut), [cut]); // eslint-disable-line react-hooks/exhaustive-deps

  const pre = "whitespace-pre-wrap font-mono text-[0.75rem] leading-relaxed text-[var(--color-text-muted)] [overflow-wrap:anywhere]";
  const button = (end = false) => (all || cut) && (
    <button type="button" aria-expanded={all} aria-label={`${all ? "Show less" : "Show all"} of ${plainly(name)}`}
      onClick={() => { setMost(all ? 0 : AT_ONCE); if (end) box.current?.scrollIntoView({ block: "nearest" }); }}
      className={`shrink-0 text-2xs text-[var(--color-text-muted)] hover:text-[var(--color-text)] coarse:min-h-11 coarse:px-4 ${lines ? "mx-auto mt-2 block" : end ? "" : "coarse:-my-2.5"}`}>
      {all ? "Show less" : "Show all"}
    </button>
  );
  const rest = all && left > 0 && (
    <button type="button" aria-label={`Show more of ${plainly(name)}`} onClick={() => setMost(most * 4)}
      className="mt-2 block text-2xs font-medium text-[var(--color-text)] hover:underline coarse:min-h-11 coarse:px-4">
      Show more ({left.toLocaleString()} characters left)
    </button>
  );
  const whole = () => drawn.map((t, i) => (
    <div key={i} className={lines ? "not-first:mt-4" : "mt-2"}>
      {(!lines || texts.length > 1) && <div className="mb-1 text-2xs font-semibold text-[var(--color-text-muted)]">{plainly(t.name)}</div>}
      <pre className={`${pre} ${lines ? "" : "rounded border border-[var(--color-border)] bg-[var(--color-panel)] p-2"}`}>{command ? <Ordered text={plainly(t.text)} /> : plainly(t.text)}</pre>
    </div>
  ));
  if (lines) return (
    <>
      <div ref={box} className={`relative overflow-hidden rounded-xl border border-[var(--color-border)] bg-[var(--color-bg)]/50 p-4 ${all ? "" : "max-h-40"}`}>
        {all ? <>{whole()}{rest}</> : <pre className={pre}>{plainly(said)}</pre>}
        {cut && !all && <div className="pointer-events-none absolute inset-x-0 bottom-0 h-12 bg-gradient-to-b from-transparent to-[var(--color-panel)]" />}
      </div>
      {button(true)}
    </>
  );
  return (
    <>
      <div className={`flex gap-3 text-[var(--color-text-muted)] ${all ? "items-start" : "items-center"}`}>
        {line !== undefined && <div ref={box} className={`min-w-0 flex-1 ${all ? "[overflow-wrap:anywhere]" : "truncate"}`}>{plainly(line)}</div>}
        {button()}
      </div>
      {all && <>{whole()}{rest}{button(true)}</>}
    </>
  );
}
