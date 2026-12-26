import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type MouseEvent,
  type ReactNode,
  type RefObject,
} from "react";
import { menuOpeners } from "@/lib/useDialogFocus";
import { createPortal } from "react-dom";
import { useDismissOnEscape } from "@/lib/useDismissOnEscape";
import { markFinger, rovingIndex, typeahead, wrapTab } from "@/lib/keyboard";

/**
 * Every floating surface in the app — dropdowns, pickers, right-click menus.
 *
 * They were each written as `absolute right-0 top-full` inside their trigger,
 * which has two failure modes and the app hit both (#12): an ancestor with
 * `overflow: hidden` (the sidebar, a scroll container) clips the menu, and a
 * trigger near the bottom or right of the window opens a menu that extends past
 * the edge with no way to reach the rest of it.
 *
 * This positions in the viewport instead: the surface is portalled to `body` so
 * no ancestor can clip it, then flipped and clamped against the window, and
 * capped to the space actually available so a long list scrolls rather than
 * overflowing. Callers keep their own contents and colours; only the geometry
 * is shared.
 */

/** Breathing room kept between a floating surface and the window edge. */
const MARGIN = 8;
/** Gap between a surface and the control it hangs off. */
const OFFSET = 4;
/** Nothing shorter than this is worth showing — below it, overlap the anchor. */
const MIN_HEIGHT = 120;

export type PopoverSide = "bottom" | "top";
export type PopoverAlign = "start" | "end" | "center";

export interface Rect {
  left: number;
  top: number;
  right: number;
  bottom: number;
  width: number;
  height: number;
}

export interface PlacementResult {
  left: number;
  top: number;
  maxHeight: number;
  /** Which side the surface actually landed on, after any flip. */
  side: PopoverSide;
}

/**
 * Where a surface of `size` should sit relative to `anchor` inside `viewport`.
 *
 * Pure, and kept apart from the component, because this is the part that is
 * easy to get subtly wrong and worth reading on its own.
 */
export function placeMenu(
  anchor: Rect,
  size: { width: number; height: number },
  viewport: { width: number; height: number },
  opts: { side: PopoverSide; align: PopoverAlign; matchAnchorWidth?: boolean },
): PlacementResult {
  const width = opts.matchAnchorWidth ? Math.max(size.width, anchor.width) : size.width;

  // Vertical: prefer the requested side, flip when the other one has materially
  // more room, and never report a max height below what a couple of rows need —
  // a cramped surface scrolls, it does not vanish.
  const roomBelow = viewport.height - anchor.bottom - OFFSET - MARGIN;
  const roomAbove = anchor.top - OFFSET - MARGIN;
  let side = opts.side;
  const preferredRoom = side === "bottom" ? roomBelow : roomAbove;
  const otherRoom = side === "bottom" ? roomAbove : roomBelow;
  if (size.height > preferredRoom && otherRoom > preferredRoom) {
    side = side === "bottom" ? "top" : "bottom";
  }
  const room = side === "bottom" ? roomBelow : roomAbove;
  // A menu at a point (a right-click) too tall for either side slides over the point, whole, as the system's own menus do.
  const over = anchor.height === 0 && size.height > room && size.height <= viewport.height - 2 * MARGIN;
  const maxHeight = over ? size.height : Math.max(MIN_HEIGHT, Math.min(size.height, room));
  const top =
    side === "bottom"
      ? Math.min(anchor.bottom + OFFSET, viewport.height - MARGIN - maxHeight)
      : Math.max(MARGIN, anchor.top - OFFSET - maxHeight);

  // Horizontal: align as asked, then slide back inside the window. Clamping
  // after aligning means an edge-anchored menu shifts along the edge instead of
  // hanging off it.
  let left =
    opts.align === "end"
      ? anchor.right - width
      : opts.align === "center"
        ? anchor.left + anchor.width / 2 - width / 2
        : anchor.left;
  left = Math.min(left, viewport.width - MARGIN - width);
  left = Math.max(MARGIN, left);

  return { left, top: Math.max(MARGIN, top), maxHeight, side };
}

function rectOf(el: HTMLElement): Rect {
  const r = el.getBoundingClientRect();
  return {
    left: r.left,
    top: r.top,
    right: r.right,
    bottom: r.bottom,
    width: r.width,
    height: r.height,
  };
}

/** A click point, as a zero-size anchor — what a right-click menu hangs off. */
export function pointRect(x: number, y: number): Rect {
  return { left: x, top: y, right: x, bottom: y, width: 0, height: 0 };
}

/** Where a menu opens: at the pointer, or under the button when it was pressed with a key, which has no place (0, 0). */
export function menuPoint(e: MouseEvent): { x: number; y: number } {
  if (e.type !== "click" || e.detail > 0) return { x: e.clientX, y: e.clientY };
  const r = e.currentTarget.getBoundingClientRect();
  return { x: r.left, y: r.bottom };
}

/** The last press: where it went down, and when it was let go. */
let press = { x: 0, y: 0, up: 0 };
window.addEventListener("pointerdown", (e) => { press = { x: e.clientX, y: e.clientY, up: 0 }; }, true);
window.addEventListener("pointerup", () => { press.up = performance.now(); }, true);

/** How long a second tap may take, and how far it lands from the first. The middle of a menu's nearest line is further off than that. */
const AGAIN_MS = 500, AGAIN_PX = 20;

/** Is this click only the press that opened the menu, tapped twice or just being let go? Then it chose nothing: the menu may have come up
 *  under the finger. A quick press anywhere else is a choice, and so is a key's (`detail` 0). */
export function openedByIt(click: { clientX: number; clientY: number; detail: number }, from: { x: number; y: number; up: number }, openedAt: number, now: number): boolean {
  return click.detail > 0 && now - Math.max(openedAt, from.up) < AGAIN_MS && Math.hypot(click.clientX - from.x, click.clientY - from.y) < AGAIN_PX;
}

/** A menu's `onClickCapture`: the press that opened it, or that brought up the lines it now `shows`, chooses nothing. */
export function useDropOpeningPress(shows: unknown) {
  const opening = useRef({ from: press, at: 0 });
  useLayoutEffect(() => { opening.current = { from: press, at: performance.now() }; }, [shows]);
  return (e: MouseEvent) => {
    // Where the finger went down, not the click's own place: Chromium moves that up to 10 px or so, towards what it hit.
    if (openedByIt({ clientX: press.x, clientY: press.y, detail: e.detail }, opening.current.from, opening.current.at, performance.now())) { e.preventDefault(); e.stopPropagation(); }
  };
}

interface PopoverProps {
  open: boolean;
  onClose: () => void;
  /** The control the surface hangs off. Ignored when `anchorRect` is given. */
  anchorRef?: RefObject<HTMLElement | null>;
  /** An explicit anchor — use `pointRect` for right-click menus. */
  anchorRect?: Rect;
  side?: PopoverSide;
  align?: PopoverAlign;
  /** Grow the surface to at least the anchor's width (comboboxes). */
  matchAnchorWidth?: boolean;
  /** Classes for the surface itself. Geometry is owned here; the rest is yours. */
  className?: string;
  /** Stacking layer. Menus opened from inside a modal need to clear it. */
  zIndex?: number;
  /** A transparent catcher behind the surface, so a click anywhere closes it. */
  backdrop?: boolean;
  children: ReactNode;
}

const FOCUSABLE = "button:not(:disabled), [href], input:not(:disabled), select, textarea, [tabindex]:not([tabindex='-1'])";

/**
 * Up and down the surface's controls, the way a menu goes: arrows, Home and
 * End, and typing a name jumps to it. A text field keeps its keys.
 */
function moveFocus(e: React.KeyboardEvent<HTMLElement>) {
  if (e.altKey || e.ctrlKey || e.metaKey) return;
  if ((e.target as HTMLElement).matches("input, textarea, select")) return;
  const items = [...e.currentTarget.querySelectorAll<HTMLElement>(FOCUSABLE)];
  if (!items.length) return;
  const i = items.indexOf(e.target as HTMLElement);
  const next = rovingIndex(e.key, i, items.length, "vertical") ?? typeahead(e, items, i);
  if (next === null) return;
  e.preventDefault();
  e.stopPropagation();
  items[next].focus();
}

export function Popover({
  open,
  onClose,
  anchorRef,
  anchorRect,
  side = "bottom",
  align = "start",
  matchAnchorWidth,
  className = "",
  zIndex = 60,
  backdrop = true,
  children,
}: PopoverProps) {
  const surfaceRef = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<PlacementResult | null>(null);
  const dropIfOpening = useDropOpeningPress(open);

  useDismissOnEscape(open, onClose);

  const measure = useCallback(() => {
    const surface = surfaceRef.current;
    if (!surface) return;
    const anchor = anchorRect ?? (anchorRef?.current ? rectOf(anchorRef.current) : null);
    if (!anchor) return;
    // Height is read from `scrollHeight` — what the content wants — rather than
    // the box we already capped, so a re-measure doesn't ratchet a long list
    // down a little further every time. Plus the border: `scrollHeight` leaves
    // it out and `maxHeight` includes it, so without it every bordered menu came
    // out 2px short and grew a scrollbar it did not need.
    const border = surface.offsetHeight - surface.clientHeight;
    const next = placeMenu(
      anchor,
      { width: surface.offsetWidth, height: surface.scrollHeight + border },
      { width: window.innerWidth, height: window.innerHeight },
      { side, align, matchAnchorWidth },
    );
    setPos((prev) =>
      prev &&
      prev.left === next.left &&
      prev.top === next.top &&
      prev.maxHeight === next.maxHeight &&
      prev.side === next.side
        ? prev
        : next,
    );
  }, [anchorRect, anchorRef, side, align, matchAnchorWidth]);

  useLayoutEffect(() => { if (open) markFinger(surfaceRef.current); }, [open]); // before it is measured
  useLayoutEffect(() => {
    if (!open) {
      setPos(null);
      return;
    }
    measure();
    // Anything that moves the anchor moves the surface: the window resizing, a
    // scroll container underneath it (capture phase, because scroll events from
    // a nested container don't bubble), or the contents themselves growing as a
    // search box filters the list.
    const remeasure = () => measure();
    window.addEventListener("resize", remeasure);
    window.addEventListener("scroll", remeasure, true);
    const ro = new ResizeObserver(remeasure);
    if (surfaceRef.current) ro.observe(surfaceRef.current);
    return () => {
      window.removeEventListener("resize", remeasure);
      window.removeEventListener("scroll", remeasure, true);
      ro.disconnect();
    };
  }, [open, measure]);

  // From the keyboard: the surface is portalled to the end of the page, so Tab
  // from its trigger never reached it. It takes focus on its first control and
  // hands it back to the trigger when it closes. Not when a text field opened
  // it (a combobox, the composer): typing carries on there.
  useEffect(() => {
    if (!open) return;
    const opener = document.activeElement as HTMLElement | null;
    if (opener?.matches("input, textarea, [contenteditable='true']")) return;
    // A dialog opened from a row of this menu hands the focus back here, the row being gone by then.
    if (surfaceRef.current && opener) menuOpeners.set(surfaceRef.current, opener);
    // A picker opens on what is picked, so the arrows start from there. A menu's on/off line is not that: Enter would switch it.
    const raf = requestAnimationFrame(() => {
      const s = surfaceRef.current;
      const items = s ? [...s.querySelectorAll<HTMLElement>(FOCUSABLE)] : [];
      const el = items.find((x) => x.matches("[aria-checked='true']:not([role='menuitemcheckbox']), [aria-selected='true']")) ?? items[0];
      el?.focus({ preventScroll: true });
      el?.scrollIntoView({ block: "nearest" });
    });
    return () => {
      cancelAnimationFrame(raf);
      // Only if focus went with the surface — not if an item moved it on (a rename box).
      const a = document.activeElement;
      if ((!a || a === document.body) && opener?.isConnected) opener.focus({ preventScroll: true });
    };
  }, [open]);

  if (!open) return null;

  const anchorWidth = matchAnchorWidth
    ? (anchorRect ?? (anchorRef?.current ? rectOf(anchorRef.current) : null))?.width
    : undefined;

  return createPortal(
    <>
      {backdrop && (
        <div
          className="fixed inset-0"
          style={{ zIndex }}
          onClickCapture={dropIfOpening}
          onClick={onClose}
          onContextMenu={(e) => {
            e.preventDefault();
            onClose();
          }}
        />
      )}
      <div
        ref={surfaceRef}
        // Marks the surface for callers that run their own outside-click check:
        // portalled contents are not inside the trigger's subtree, so a plain
        // `contains` test reads a click on a menu row as a click outside.
        data-mz-popover=""
        onClickCapture={dropIfOpening}
        onKeyDown={(e) => { wrapTab(e, e.currentTarget); moveFocus(e); }}
        className={`fixed overflow-y-auto overscroll-contain ${className}`}
        style={{
          zIndex: zIndex + 1,
          left: pos?.left ?? 0,
          top: pos?.top ?? 0,
          maxHeight: pos?.maxHeight,
          maxWidth: `calc(100vw - ${MARGIN * 2}px)`,
          minWidth: anchorWidth,
          // Until the first measurement lands the surface has no honest place to
          // be; painting it at 0,0 for a frame reads as a flicker in the corner.
          visibility: pos ? "visible" : "hidden",
        }}
      >
        {children}
      </div>
    </>,
    document.body,
  );
}
