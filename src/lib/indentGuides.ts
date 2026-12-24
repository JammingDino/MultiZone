/** Columns per indent level — the same two spaces Tab inserts. */
export const INDENT = 2;

/**
 * The indent guides, as text.
 *
 * Every editor draws faint vertical lines down each level of indentation, and
 * the cheap way to get them is to notice that the columns they occupy are
 * blank by definition. So this builds one line per line of the file holding a
 * box-drawing character at each indent step and spaces elsewhere, and paints
 * it underneath in the same metrics. No per-line elements, no measuring of
 * character widths — a string, in a `<pre>`, that lands exactly where the
 * whitespace already is.
 *
 * A blank line gets the guides of the shallower of its neighbours, so a gap
 * inside a block does not cut the lines in half.
 */
export function indentGuides(value: string): string {
  const depth = value.split("\n").map((line) => {
    if (line.trim() === "") return -1;
    const lead = /^[ \t]*/.exec(line)?.[0] ?? "";
    return Math.floor(lead.replace(/\t/g, " ".repeat(INDENT)).length / INDENT);
  });
  for (let i = 0; i < depth.length; i++) {
    if (depth[i] !== -1) continue;
    let end = i; // the run of blank lines is filled in one go, or a long one is scanned again for each of its lines
    while (end < depth.length && depth[end] === -1) end++;
    depth.fill(Math.min(depth[i - 1] ?? 0, depth[end] ?? 0), i, end);
    i = end;
  }
  return depth.map((d) => ("\u2502" + " ".repeat(INDENT - 1)).repeat(d)).join("\n");
}
