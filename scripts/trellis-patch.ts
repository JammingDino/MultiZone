/**
 * Small changes to Trellis (the tiles), made as the app is built: node_modules is never edited, so they survive `npm ci`.
 *
 * 1. A tab behind another. Trellis sets `visibility: hidden` and `inert` on it. Every element inside inherits both, so
 *    switching tabs restyled the whole of the chat being left and the whole of the one coming in. `data-behind` marks it
 *    instead and src/styles.css skips its contents (`content-visibility: hidden`): not drawn, not focusable, not found by
 *    find in page, not read out, not clickable. Web views without that (Safari before 18) keep Trellis's way.
 * 2. Scrolling the picked tab into view measured the strip in the middle of the switch, which made the page lay itself
 *    out an extra time. It now measures after the frame with the new tab is drawn.
 * 3. Panes feel (20 Dec):
 *    - Smallest pane: Trellis lets a pane shrink to 80 px wide and a tab bar plus 28 px tall, a sliver nothing fits in.
 *      `--mz-pane-min-w` / `--mz-pane-min-h` (set by Tiles from the interface size) replace both.
 *    - Drop zones: the line between two panes took a drop within 4 px of it. Now 8 (the window's edge stays 8).
 *    - Dead zone: a finger or a pen wobbles more than a mouse, so a press on a tab turns into a drag after 10 / 8 px
 *      instead of 6.
 *    - Reordering tabs measured the strip once, before the press picked the tab, and the picked tab is wider in a
 *      narrow pane (styles.css), so tabs overlapped and the drop could land back where it started. Measured each move,
 *      where layout has them (offsetLeft: the slide this sets is a transform, and may be mid-transition).
 *    - Escape while dragging a divider puts it back (a tab drag already had this).
 *    - A drop that opens a pane beside another says so ("Open beside"), as a drop into a tab bar says "Add as tab".
 *
 * Each `from` must be in Trellis exactly once, or the build and scripts/trellis-patch.test.mjs fail: when Trellis moves,
 * read what changed there before updating these.
 */
export const TRELLIS = "0.3.0";

const EDITS: [from: string, to: string][] = [
  [
    `      setStyle(record.shell, "visibility", "hidden");\n      setAttr(record.shell, "inert", "");`,
    `      mzBehind(record.shell, true);`,
  ],
  [`    setStyle(shell, "visibility", selected && !concealed ? "" : "hidden");\n`, ``],
  [`    setAttr(shell, "inert", selected && !concealed ? null : "");`, `    mzBehind(shell, !(selected && !concealed));`],
  [
    `  function revealTab(list, tab) {\n`,
    `  function mzBehind(shell, behind) {
    if (mzSkips ??= !!globalThis.CSS?.supports?.("content-visibility", "hidden")) {
      if (behind && !shell.hasAttribute("data-behind")) mzUnfocus(shell);
      setAttr(shell, "data-behind", behind ? "" : null);
      setAttr(shell, "aria-hidden", behind ? "true" : null);
    } else {
      setStyle(shell, "visibility", behind ? "hidden" : "");
      setAttr(shell, "inert", behind ? "" : null);
    }
  }
  let mzSkips;
  // After the frame: by then the tab coming in usually has the focus already. Otherwise typing must not go on in the one behind.
  function mzUnfocus(shell) {
    requestAnimationFrame(() => setTimeout(() => {
      if (shell.hasAttribute("data-behind") && shell.contains(document.activeElement)) document.activeElement.blur();
    }));
  }
  function revealTab(list, tab) {
    requestAnimationFrame(() => setTimeout(() => tab.isConnected && tab.hasAttribute("data-selected") && mzRevealTab(list, tab)));
  }
  function mzRevealTab(list, tab) {\n`,
  ],
  // 3. Panes feel.
  [`  let tabbarHeight = 34;\n`, `  let tabbarHeight = 34;\n  let mzMin = { w: PANEL_MIN.w, h: 28 };\n`],
  [
    `    if (Number.isFinite(t)) tabbarHeight = t;\n`,
    `    if (Number.isFinite(t)) tabbarHeight = t;
    const mw = parseFloat(style.getPropertyValue("--mz-pane-min-w")), mh = parseFloat(style.getPropertyValue("--mz-pane-min-h"));
    mzMin = { w: Number.isFinite(mw) ? mw : PANEL_MIN.w, h: Number.isFinite(mh) ? mh : 28 };\n`,
  ],
  [`axis === "x" ? PANEL_MIN.w : tabbarHeight + 28) + gap`, `axis === "x" ? mzMin.w : tabbarHeight + mzMin.h) + gap`],
  [`var MIN_SEAM_HIT_WIDTH = 8;`, `var MIN_SEAM_HIT_WIDTH = 16;`],
  // The window's edge keeps Trellis's 8 px: more and it takes the top of every top tab bar, where a tab drop belongs.
  [`        Math.max(host.inset() * 2, MIN_SEAM_HIT_WIDTH)\n`, `        Math.max(host.inset() * 2, 8)\n`],
  [
    `      if (Math.hypot(e.clientX - d.start.x, e.clientY - d.start.y) < THRESHOLD) return;`,
    `      if (Math.hypot(e.clientX - d.start.x, e.clientY - d.start.y) < (e.pointerType === "touch" ? 10 : e.pointerType === "pen" ? 8 : THRESHOLD)) return;`,
  ],
  [
    `    const sort = d.tabSort;\n    sort.started = true;\n`,
    `    const sort = d.tabSort;
    for (const item of sort.items) {
      const op = item.el.offsetParent;
      item.x = (op ? op.getBoundingClientRect().left + op.clientLeft - op.scrollLeft : 0) + item.el.offsetLeft;
      item.width = item.el.offsetWidth;
    }
    const grabbed = sort.items.find((item) => item.id === d.pendingTab);
    if (grabbed && !sort.started) sort.grab = Math.max(0, Math.min(grabbed.width, d.start.x - grabbed.x));
    sort.started = true;\n`,
  ],
  [`      el.removeEventListener("pointermove", move);\n`, `      window.removeEventListener("keydown", esc, true);\n      el.removeEventListener("pointermove", move);\n`],
  [
    `    el.addEventListener("pointermove", move);\n    el.addEventListener("pointerup", up);\n`,
    `    const esc = (ev) => {
      if (ev.key !== "Escape") return;
      ev.preventDefault();
      ev.stopPropagation();
      doc = origin;
      up();
      entries = layoutRects(doc.root, layoutMetrics());
      render();
    };
    window.addEventListener("keydown", esc, true);
    el.addEventListener("pointermove", move);\n    el.addEventListener("pointerup", up);\n`,
  ],
  [`    d.dropLabel = "";\n    const setSlotFrom`, `    d.dropLabel = next?.kind === "dock" ? "Open beside" : "";\n    const setSlotFrom`],
];

export function patchTrellis(code: string): string {
  for (const [from, to] of EDITS) {
    if (code.split(from).length !== 2) throw new Error(`Trellis is not the ${TRELLIS} that scripts/trellis-patch.ts changes; missing:\n${from}`);
    code = code.replace(from, () => to);
  }
  return code;
}
