import { useEffect, type RefObject } from "react";
import { stripPlace } from "./stripSnap";

/** Keeps a sideways strip on whole items (styles.css `.mz-strip` holds a swipe to them) with the one in front in
 *  sight. A strip standing upright, as the Settings rail on a wide window, is left alone. */
export function useStripSnap(ref: RefObject<HTMLElement | null>, itemSel: string, activeSel: string) {
  useEffect(() => {
    const strip = ref.current;
    if (!strip) return;
    let last = "", pad = 0;
    const place = () => {
      const css = getComputedStyle(strip), items = [...strip.querySelectorAll<HTMLElement>(itemSel)].filter((el) => el.offsetWidth);
      if (css.flexDirection !== "row") {
        if (last) strip.style.paddingRight = "";
        last = ""; pad = 0;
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
    };
    place();
    const size = new ResizeObserver(place);
    const watch = () => { size.disconnect(); size.observe(strip); strip.querySelectorAll(itemSel).forEach((el) => size.observe(el)); };
    watch();
    const change = new MutationObserver(() => { watch(); place(); });
    change.observe(strip, { childList: true, subtree: true, attributes: true, attributeFilter: ["aria-current"] });
    return () => { size.disconnect(); change.disconnect(); };
  }, [ref, itemSel, activeSel]);
}
