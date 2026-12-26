import { useEffect, useRef, type RefObject } from "react";
import { flushSync } from "react-dom";

/**
 * Two fingers on `scroller` zoom the pictures or pages in it, about the point
 * between them. `zoom` has to set their size: the spot on the picture that was
 * under the fingers is scrolled back under them after every step, which is also
 * what makes two fingers pan.
 *
 * Touch events and not pointer events: the browser takes a pointer away once it
 * scrolls, and one finger has to keep scrolling.
 */
export function usePinchZoom(
  scroller: RefObject<HTMLElement | null>,
  zoom: number,
  setZoom: (z: number) => void,
  min: number,
  max: number,
  /** Something the scroller only exists after. */
  ready: unknown = true,
) {
  const now = useRef({ zoom, setZoom });
  now.current = { zoom, setZoom };
  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    let grip: { apart: number; zoom: number; on: Element; fx: number; fy: number } | null = null;
    const fingers = ([a, b]: TouchList) => ({
      apart: Math.max(1, Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY)),
      x: (a.clientX + b.clientX) / 2,
      y: (a.clientY + b.clientY) / 2,
    });
    const start = (e: TouchEvent) => {
      if (e.touches.length !== 2) { grip = null; return; }
      const f = fingers(e.touches);
      const off = (n: Element) => { const r = n.getBoundingClientRect(); return Math.max(r.top - f.y, f.y - r.bottom, 0); };
      const on = [...el.querySelectorAll("img, canvas")].sort((a, b) => off(a) - off(b))[0];
      if (!on) return;
      if (e.cancelable) e.preventDefault();
      const r = on.getBoundingClientRect();
      grip = { apart: f.apart, zoom: now.current.zoom, on, fx: (f.x - r.left) / r.width, fy: (f.y - r.top) / r.height };
    };
    const move = (e: TouchEvent) => {
      if (!grip || e.touches.length !== 2) return;
      if (e.cancelable) e.preventDefault();
      const f = fingers(e.touches);
      // At once, so the picture is never painted at its new size in its old place.
      flushSync(() => now.current.setZoom(Math.min(max, Math.max(min, (grip!.zoom * f.apart) / grip!.apart))));
      const r = grip.on.getBoundingClientRect();
      el.scrollLeft += r.left + grip.fx * r.width - f.x;
      el.scrollTop += r.top + grip.fy * r.height - f.y;
    };
    const end = (e: TouchEvent) => { if (e.touches.length < 2) grip = null; };
    // The page's own pinch, which iOS does whatever the viewport says.
    el.style.touchAction = "pan-x pan-y";
    const hard = { passive: false };
    el.addEventListener("touchstart", start, hard);
    el.addEventListener("touchmove", move, hard);
    el.addEventListener("touchend", end);
    el.addEventListener("touchcancel", end);
    return () => {
      el.removeEventListener("touchstart", start);
      el.removeEventListener("touchmove", move);
      el.removeEventListener("touchend", end);
      el.removeEventListener("touchcancel", end);
    };
  }, [scroller, min, max, ready]);
}
