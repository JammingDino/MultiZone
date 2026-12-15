/**
 * Small changes to Trellis (the tiles), made as the app is built: node_modules is never edited, so they survive `npm ci`.
 *
 * 1. A tab behind another. Trellis sets `visibility: hidden` and `inert` on it. Every element inside inherits both, so
 *    switching tabs restyled the whole of the chat being left and the whole of the one coming in. `data-behind` marks it
 *    instead and src/styles.css skips its contents (`content-visibility: hidden`): not drawn, not focusable, not found by
 *    find in page, not read out, not clickable. Web views without that (Safari before 18) keep Trellis's way.
 * 2. Scrolling the picked tab into view measured the strip in the middle of the switch, which made the page lay itself
 *    out an extra time. It now measures after the frame with the new tab is drawn.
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
];

export function patchTrellis(code: string): string {
  for (const [from, to] of EDITS) {
    if (code.split(from).length !== 2) throw new Error(`Trellis is not the ${TRELLIS} that scripts/trellis-patch.ts changes; missing:\n${from}`);
    code = code.replace(from, () => to);
  }
  return code;
}
