import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { contentKey, useKept } from "@/lib/kept";
import { Copy, Check, Table2, BarChart3, Quote } from "lucide-react";
import {
  type ChartData,
  type ChartTheme,
  formatValue,
  readChartTheme,
  renderChartSvg,
  seriesColor,
} from "@/lib/chart";
import { CHROME_QUIET } from "@/lib/chrome";
import { useApp } from "@/store/app";

/**
 * The active chart palette, kept current.
 *
 * The theme is applied as inline custom properties on `<html>` (see the app
 * store's `applyTheme`) and the mode as a class on the same element, so one
 * observer over both attributes catches a mode switch, an accent change and a
 * repainted background alike — which is the difference between a chart that is
 * theme-aware and one that was theme-aware when it was first drawn.
 */
export function useChartTheme(): ChartTheme {
  const [theme, setTheme] = useState<ChartTheme>(() => readChartTheme());
  useEffect(() => {
    const obs = new MutationObserver(() => setTheme(readChartTheme()));
    obs.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["class", "style"],
    });
    return () => obs.disconnect();
  }, []);
  return theme;
}

/** The chart's own width, so it fills the message column rather than guessing at it. */
function useMeasuredWidth(fallback: number): [React.RefObject<HTMLDivElement | null>, number] {
  const ref = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(fallback);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const apply = () => {
      const w = el.clientWidth;
      if (w > 0) setWidth(Math.round(w));
    };
    apply();
    const obs = new ResizeObserver(apply);
    obs.observe(el);
    return () => obs.disconnect();
  }, []);
  return [ref, width];
}

/** Column-major view of the chart's own numbers, for the data table behind it. */
function chartAsTable(data: ChartData): { headers: string[]; rows: string[][] } {
  const headers = ["", ...data.series.map((s) => s.name)];
  const rows = data.labels.map((label, i) => [
    label,
    ...data.series.map((s) => {
      const v = s.values[i];
      return v === null || v === undefined ? "" : formatValue(v, data.unit);
    }),
  ]);
  return { headers, rows };
}

/**
 * The chart as the ```chart fence that produces it (0.16.1).
 *
 * "Addressable" here means the next turn works from the numbers rather than
 * re-deriving them, so the reference *is* the data — the same JSON the tool
 * takes, which this app renders back as a chart and any model reads as a table
 * of numbers with a title on it.
 */
function chartReference(data: ChartData): string {
  const spec = {
    type: data.type,
    title: data.title,
    labels: data.labels,
    stacked: data.stacked || undefined,
    horizontal: data.horizontal || undefined,
    unit: data.unit,
    series: data.series.map((s) => ({ name: s.name, values: s.values, points: s.points })),
  };
  const what = data.title ? `the chart “${data.title}”` : "this chart";
  return `About ${what}:

\`\`\`chart
${JSON.stringify(spec, null, 2)}
\`\`\``;
}

/** Where the hover layer says the pointer is: a category, and where to put its tooltip. */
interface Hover {
  i: number;
  x: number;
  y: number;
  flip: boolean;
}

/** `height` is the plot's, before the legend; 300 unless the host wants a shorter chart. */
export function ChartBlock({ data, caption, height }: { data: ChartData; caption?: string; height?: number }) {
  const theme = useChartTheme();
  const [hover, setHover] = useState<Hover | null>(null);
  const setComposerDraft = useApp((s) => s.setComposerDraft);
  const [ref, shown] = useMeasuredWidth(600);
  const width = Math.round(shown / useApp((s) => s.uiPx / 16)); // drawn as at 100%, then shown at the interface size, words and all
  const [showData, setShowData] = useKept(`chartData:${useMemo(() => contentKey(JSON.stringify(data)), [data])}`, false);
  const [copied, setCopied] = useState(false);

  // Horizontal bars grow downward with their categories; everything else keeps
  // a fixed plot so a chart does not change shape as its series are read.
  const plotHeight =
    data.type === "bar" && data.horizontal
      ? Math.max(180, Math.min(560, data.labels.length * 34 + 60))
      : height ?? 300;

  // One id namespace per block: two charts in one answer both define
  // `tex-1`, and duplicate ids in a document resolve to whichever came first.
  const idPrefix = useMemo(() => `mzc${Math.random().toString(36).slice(2, 8)}`, []);

  const svg = useMemo( // the object is kept too: React 19 sets the HTML again for a new one, at every move of the pointer
    () => ({
      __html: renderChartSvg(data, theme, {
        width: Math.max(280, width),
        height: plotHeight,
        idPrefix,
        hover: true,
      }),
    }),
    [data, theme, width, plotHeight, idPrefix],
  );

  const table = useMemo(() => chartAsTable(data), [data]);

  // The SVG's hover layer marks each category's slot with `data-i`; the
  // tooltip is HTML beside it, so its text is React's (escaped) and themed.
  function onPointerMove(e: React.PointerEvent<HTMLDivElement>) {
    const hit = (e.target as Element).closest?.("[data-i]");
    const box = ref.current?.getBoundingClientRect();
    if (!hit || !box) return setHover(null);
    const slot = hit.getBoundingClientRect();
    const x = data.type === "bar" && data.horizontal ? e.clientX - box.left : slot.left + slot.width / 2 - box.left;
    setHover({ i: Number(hit.getAttribute("data-i")), x, y: e.clientY - box.top, flip: x > box.width * 0.6 });
  }

  // Keyboard: the chart is one tab stop; arrows step through the categories
  // and show the same tooltip and highlight as the pointer does.
  const hoverable = data.type !== "pie" && data.type !== "scatter" && data.labels.length > 0;
  function showAt(i: number) {
    const box = ref.current?.getBoundingClientRect();
    const slot = ref.current?.querySelector(`[data-i="${i}"]`)?.getBoundingClientRect();
    if (!box || !slot) return;
    const x = slot.left + slot.width / 2 - box.left;
    setHover({ i, x, y: slot.top + slot.height * 0.3 - box.top, flip: x > box.width * 0.6 });
  }
  function onKeyDown(e: React.KeyboardEvent) {
    const last = data.labels.length - 1;
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    if (step) {
      e.preventDefault();
      showAt(Math.min(last, Math.max(0, hover ? hover.i + step : step > 0 ? 0 : last)));
    } else if (e.key === "Home" || e.key === "End") {
      e.preventDefault();
      showAt(e.key === "Home" ? 0 : last);
    } else if (e.key === "Escape") setHover(null);
  }
  useEffect(() => {
    ref.current?.querySelectorAll(".mzc-hit").forEach((g) => g.classList.toggle("mzc-on", g.getAttribute("data-i") === String(hover?.i)));
  }, [hover?.i, svg]);

  async function onCopy() {
    const tsv = [table.headers, ...table.rows].map((r) => r.join("\t")).join("\n");
    await navigator.clipboard.writeText(tsv);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  }

  return (
    <div className="my-2 overflow-hidden rounded-md border border-[var(--color-border)] bg-[var(--color-panel)]">
      <div className="w-full px-2 pt-2">
        {/* Generated by `renderChartSvg` from data this app already holds; every
            piece of user or model text in it is escaped on the way in. Measured
            inside the padding: clientWidth counts padding, which overflowed the card. */}
        <div
          className="relative rounded focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--color-accent)]"
          onPointerMove={onPointerMove}
          onPointerLeave={() => setHover(null)}
          {...(hoverable && {
            tabIndex: 0,
            "aria-label": `${data.title ?? "Chart"}: use the arrow keys to read each value`,
            onKeyDown,
            onFocus: () => showAt(hover?.i ?? 0),
            onBlur: () => setHover(null),
          })}
        >
          <div ref={ref} className={`w-full ${width === shown ? "" : "[&>svg]:h-auto [&>svg]:w-full"}`} dangerouslySetInnerHTML={svg} />
          {hover && data.labels[hover.i] !== undefined && (
            <div
              role="tooltip"
              aria-live="polite"
              className="pointer-events-none absolute z-10 min-w-28 rounded-md border font-sans border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1.5 text-xs shadow-lg"
              style={{
                top: Math.max(0, hover.y - 16),
                ...(hover.flip ? { right: `calc(100% - ${hover.x - 12}px)` } : { left: hover.x + 12 }),
              }}
            >
              <div className="mb-1 text-[var(--color-text-muted)]">{data.labels[hover.i]}</div>
              {data.series.map((s, k) => {
                const v = s.values[hover.i];
                return (
                  <div key={k} className="flex items-center gap-2 whitespace-nowrap">
                    <span className="h-0.5 w-3 rounded" style={{ background: seriesColor(theme, k, s.color) }} />
                    <span className="font-semibold tabular-nums">{v === null || v === undefined ? "—" : formatValue(v, data.unit)}</span>
                    {data.series.length > 1 && <span className="text-[var(--color-text-muted)]">{s.name}</span>}
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </div>

      {caption && (
        <div className="px-3 pb-1 text-center text-xs text-[var(--color-text-muted)]">{caption}</div>
      )}

      <div className="flex items-center justify-end gap-1 border-t border-[var(--color-border)] px-2 py-1 text-xs text-[var(--color-text-muted)]">
        <button
          onClick={() => setShowData((v) => !v)}
          className={`flex items-center gap-1 rounded px-1.5 py-0.5 ${CHROME_QUIET}`}
        >
          {showData ? <BarChart3 size={12} /> : <Table2 size={12} />}
          {showData ? "hide data" : "data"}
        </button>
        <button
          onClick={() => setComposerDraft(chartReference(data), "append")}
          title="Put this chart's data in the message box"
          className={`flex items-center gap-1 rounded px-1.5 py-0.5 ${CHROME_QUIET}`}
        >
          <Quote size={12} /> ask about this
        </button>
        <button onClick={onCopy} className={`flex items-center gap-1 rounded px-1.5 py-0.5 ${CHROME_QUIET}`}>
          {copied ? <Check size={12} /> : <Copy size={12} />}
          {copied ? "copied" : "copy"}
        </button>
      </div>

      {showData && (
        <div className="max-h-72 overflow-auto border-t border-[var(--color-border)]">
          <table className="w-full text-xs">
            <thead className="sticky top-0 bg-[var(--color-panel)]">
              <tr>
                {table.headers.map((h, i) => (
                  <th
                    key={i}
                    className="border-b border-[var(--color-border)] px-2 py-1 text-left font-medium text-[var(--color-text-muted)]"
                  >
                    {h}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {table.rows.map((row, i) => (
                <tr key={i}>
                  {row.map((cell, j) => (
                    <td
                      key={j}
                      className={`border-b border-[var(--color-border)] px-2 py-1 ${
                        j === 0 ? "text-[var(--color-text-muted)]" : "tabular-nums"
                      }`}
                    >
                      {cell}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}

/** The error state for a call that named a chart but gave nothing chartable. */
export function ChartError({ message }: { message: string }) {
  return (
    <div className="my-2 rounded border border-[var(--color-danger)] bg-[var(--color-panel)] p-3 text-xs">
      <div className="mb-1 text-[var(--color-danger-ink)]">Chart error:</div>
      <pre className="whitespace-pre-wrap">{message}</pre>
    </div>
  );
}
