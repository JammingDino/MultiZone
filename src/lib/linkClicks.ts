/**
 * What a click on a link does. The app is one page: a link that loads in its place takes the app away, `target="_blank"`
 * does nothing in the Mac's window and opens a bare second window in the Windows one.
 * "web" opens in the browser, "here" is a place on this page (a footnote), "nowhere" would load a second copy of the app.
 */
export function linkKind(href: string): "web" | "here" | "nowhere" | "own" {
  if (/^(https?|mailto|tel):/i.test(href)) return "web";
  if (/^#./.test(href)) return "here";
  return /^blob:/i.test(href) ? "own" : "nowhere";
}

let onClick = (_: MouseEvent) => {};
/** For what keeps its clicks from the window, as a dialog does. */
export const linkClick = (e: MouseEvent) => onClick(e);

/** Installed once a window. In the bubble phase, so a link with a handler of its own (`preventDefault`) keeps it. */
export function installLinkClicks(open: (url: string) => void) {
  onClick = (e) => {
    if (e.defaultPrevented || e.button > 1 || !(e.target instanceof Element)) return;
    const a = e.target.closest("a");
    const href = (a?.getAttribute("href") ?? a?.getAttribute("xlink:href"))?.trim(); // a diagram's links are xlink
    if (!a || href === undefined || a.hasAttribute("download")) return;
    const kind = linkKind(href);
    if (kind === "own") return;
    e.preventDefault();
    if (kind === "web") return open(href);
    if (kind !== "here") return;
    // Footnote ids repeat from answer to answer: the one meant is in the same answer.
    const to = (a.closest(".markdown") ?? document).querySelector<HTMLElement>(`[id="${CSS.escape(href.slice(1))}"]`);
    if (!to) return;
    to.scrollIntoView({ block: "nearest" });
    to.tabIndex = -1;
    to.focus({ preventScroll: true });
  };
  window.addEventListener("click", onClick);
  window.addEventListener("auxclick", onClick);
}
