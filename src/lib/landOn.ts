/**
 * Waits for a block that may not be drawn yet (a page's numbers arrive after it
 * opens), hands it to `reveal` once, then stays on it while what loads pushes it
 * about. The user's first scroll, press or key ends all of it, as does `limitMs`.
 */
export function landOn(
  rootSelector: string,
  find: (root: HTMLElement) => HTMLElement | null,
  reveal: (el: HTMLElement) => void,
  scroll: (el: HTMLElement) => void,
  limitMs = 15_000,
): () => void {
  const EVENTS = ["wheel", "pointerdown", "keydown", "touchstart"];
  let target: HTMLElement | null = null;
  let at = "";
  const look = () => {
    const root = document.querySelector<HTMLElement>(rootSelector);
    if (!root) return;
    const found = target?.isConnected ? target : find(root);
    if (!found) return;
    // Where it sits in the page and how far the page can scroll: unchanged by scrolling itself.
    const now = `${Math.round(found.getBoundingClientRect().top - root.getBoundingClientRect().top + root.scrollTop)} ${root.scrollHeight}`;
    if (found !== target) reveal((target = found));
    else if (now !== at) scroll(found);
    at = now;
  };
  const watch = new MutationObserver(look);
  const stop = () => {
    watch.disconnect();
    clearTimeout(end);
    for (const e of EVENTS) window.removeEventListener(e, stop, true);
  };
  const end = setTimeout(stop, limitMs);
  for (const e of EVENTS) window.addEventListener(e, stop, { capture: true, passive: true });
  watch.observe(document.body, { childList: true, subtree: true });
  setTimeout(look, 0);
  return stop;
}
