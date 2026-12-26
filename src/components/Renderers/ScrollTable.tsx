import { Children, isValidElement, useLayoutEffect, useRef, useState, type ComponentProps, type ReactElement } from "react";

/** The scroller the table goes up and down in: the thread, a file, a card. */
function scrollerOf(el: Element | null): Element | null {
  for (let e = el?.parentElement ?? null; e; e = e.parentElement) if (/auto|scroll/.test(getComputedStyle(e).overflowY)) return e;
  return null;
}

/**
 * A table that scrolls sideways in a box of its own. Its headings can't stick to the page's scroller from in there, so once
 * they have gone off the top a copy of that row stands in for them, above the box: the same widths, moved sideways with
 * the table, and pressed the same way. The row itself stays the one that is read out and that the keyboard reaches.
 */
export function ScrollTable({ className = "", children, ...rest }: ComponentProps<"table">) {
  const top = useRef<HTMLDivElement>(null), scroll = useRef<HTMLDivElement>(null), copy = useRef<HTMLDivElement>(null);
  const [cols, setCols] = useState<number[] | null>(null); // the headings' widths while they are off the top
  const [pad, setPad] = useState("0px");
  const head = Children.toArray(children).find((c): c is ReactElement<ComponentProps<"thead">> => isValidElement(c) && c.type === "thead");

  const row = Children.toArray(head?.props.children).find((c): c is ReactElement<ComponentProps<"tr">> => isValidElement(c));
  const count = Children.count(row?.props.children);

  useLayoutEffect(() => {
    const mark = top.current, cells = [...(scroll.current?.querySelectorAll<HTMLElement>("thead th") ?? [])];
    if (!mark || !cells.length) return;
    mark.style.top = `${(cells[0].offsetParent as HTMLElement).offsetTop + cells[0].offsetTop}px`;
    const scroller = scrollerOf(mark);
    if (scroller) setPad(getComputedStyle(scroller).paddingTop); // sticky stops below it, and rows would show above
    const measure = () => setCols(cells.map((c) => c.offsetWidth));
    const sizes = new ResizeObserver(measure);
    // Everything below the view counts as in it, so a jump from under the table to past it is noticed too.
    const seen = new IntersectionObserver(([e]) => {
      sizes.disconnect();
      if (e.isIntersecting) return setCols(null);
      cells.forEach((c) => sizes.observe(c)); // measures at once, and again as a filter or the pane changes them
    }, { root: scroller, rootMargin: "0px 0px 9999999px 0px" });
    seen.observe(mark);
    return () => { seen.disconnect(); sizes.disconnect(); };
  }, [count]);

  const follow = () => { if (copy.current && scroll.current) copy.current.scrollLeft = scroll.current.scrollLeft; };
  useLayoutEffect(() => {
    follow();
    copy.current?.querySelectorAll("button").forEach((b) => (b.tabIndex = -1));
  });

  return (
    <div className={`relative ${className}`}>
      <div ref={top} className="absolute" />
      {cols && head && (
        // As tall as the table, so the copy leaves with its last row.
        <div aria-hidden="true" className="mz-stuck-head pointer-events-none absolute inset-0 z-[5] select-none print:hidden">
          <div ref={copy} className="pointer-events-auto sticky overflow-hidden" style={{ top: `-${pad}` }}>
            <table {...rest} style={{ width: cols.reduce((a, b) => a + b, 0), minWidth: 0, margin: 0, tableLayout: "fixed" }}>
              <colgroup>{cols.map((w, i) => <col key={i} style={{ width: w }} />)}</colgroup>
              <thead>{head.props.children}</thead>
            </table>
          </div>
        </div>
      )}
      <div ref={scroll} className="overflow-x-auto coarse:-mt-3.5 coarse:pt-3.5" onScroll={follow}>
        <table {...rest}>{children}</table>
      </div>
    </div>
  );
}
