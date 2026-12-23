import { useEffect, type RefObject } from "react";
import { stripPlace } from "./stripSnap";

const ARROW = 20; // px at the right end the arrow takes

/** Keeps a sideways strip on whole items (styles.css `.mz-strip` holds a swipe to them) with the one in front in
 *  sight. A strip standing upright, as the Settings rail on a wide window, is left alone. */
export function useStripSnap(ref: RefObject<HTMLElement | null>, itemSel: string, activeSel: string) {
  useEffect(() => {
    const strip = ref.current;
    if (!strip) return;
    let last = "", pad = 0;
    // At rest an item the right edge would cut is not shown; an arrow there says that there are more (styles.css `data-more`).
    const rest = () => {
      const row = getComputedStyle(strip).flexDirection === "row", box = strip.getBoundingClientRect(), more = row && strip.scrollLeft + strip.clientWidth < strip.scrollWidth - pad - 2;
      strip.toggleAttribute("data-more", more);
      for (const el of strip.querySelectorAll<HTMLElement>(itemSel)) {
        const r = el.getBoundingClientRect();
        el.toggleAttribute("data-cut", more && r.left > box.left + 4 && r.left < box.right && r.right > box.right - ARROW);
      }
    };
    let still = 0, put = -1;
    const moved = () => {
      if (Math.abs(strip.scrollLeft - put) < 1) return; // placed below, not swiped
      put = -1;
      window.clearTimeout(still);
      still = window.setTimeout(rest, 140);
      strip.querySelectorAll("[data-cut]").forEach((el) => el.removeAttribute("data-cut"));
    };
    const place = () => {
      const css = getComputedStyle(strip), items = [...strip.querySelectorAll<HTMLElement>(itemSel)].filter((el) => el.offsetWidth);
      if (css.flexDirection !== "row") {
        if (last) { strip.style.paddingRight = ""; pad = 0; rest(); }
        last = "";
        return;
      }
      const padL = parseFloat(css.paddingLeft), padR = parseFloat(css.paddingRight) - pad, box = strip.getBoundingClientRect().left;
      const at = items.map((el) => { const r = el.getBoundingClientRect(); return { start: r.left - box + strip.scrollLeft - padL, width: r.width }; });
      const end = at.length ? at[at.length - 1].start + at[at.length - 1].width + padL + padR : 0;
      const active = items.findIndex((el) => el.matches(activeSel));
      // Only when what is in front or the room changes, so a swipe is not pulled back.
      const key = [active, strip.clientWidth, Math.round(end)].join();
      if (key === last) return;
      last = key;
      const to = stripPlace(at, strip.clientWidth - padL, end - strip.clientWidth, active);
      pad = to.pad;
      strip.style.paddingRight = pad ? `${padR + pad}px` : "";
      strip.scrollLeft = to.scroll;
      put = strip.scrollLeft;
      rest();
    };
    place();
    const size = new ResizeObserver(place);
    const watch = () => { size.disconnect(); size.observe(strip); strip.querySelectorAll(itemSel).forEach((el) => size.observe(el)); };
    watch();
    const change = new MutationObserver(() => { watch(); place(); });
    change.observe(strip, { childList: true, subtree: true, attributes: true, attributeFilter: ["aria-current"] });
    strip.addEventListener("scroll", moved, { passive: true });
    return () => { size.disconnect(); change.disconnect(); window.clearTimeout(still); strip.removeEventListener("scroll", moved); };
  }, [ref, itemSel, activeSel]);
}
