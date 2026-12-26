// A name cut short with "…" must still be readable: on hover it gets the whole of it, wherever it is drawn (T361).
type Cut = Pick<HTMLElement, "scrollWidth" | "clientWidth" | "scrollHeight" | "clientHeight" | "textContent" | "title" | "parentElement" | "closest" | "dataset" | "removeAttribute">;

/** Give the cut-off text at or just above `from` its whole self as a title, unless it or something around it has one already. */
export function nameWhole(from: Cut | null, style: (el: Cut) => Pick<CSSStyleDeclaration, "textOverflow" | "webkitLineClamp">): void {
  for (let el = from, up = 0; el && up < 3; el = el.parentElement, up++) {
    // One set here earlier: the row may show something else by now.
    if (el.dataset.whole !== undefined) { delete el.dataset.whole; el.removeAttribute("title"); }
    const s = style(el);
    const cut = (s.textOverflow === "ellipsis" && el.scrollWidth > el.clientWidth) || (!!s.webkitLineClamp && s.webkitLineClamp !== "none" && el.scrollHeight > el.clientHeight + 1);
    if (cut && !el.closest("[title]")) {
      el.title = (el.textContent ?? "").slice(0, 1000); // a clamped preview can hold a whole file
      el.dataset.whole = "";
      return;
    }
  }
}

export function showFullNames(): void {
  addEventListener("pointerover", (e) => { if (e.pointerType === "mouse" && e.target instanceof HTMLElement) nameWhole(e.target, (el) => getComputedStyle(el as HTMLElement)); }, { capture: true, passive: true });
}
