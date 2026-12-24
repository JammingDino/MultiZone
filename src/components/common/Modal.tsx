import { X } from "lucide-react";
import { useId, useLayoutEffect, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useDismissOnEscape } from "@/lib/useDismissOnEscape";
import { useDialogFocus } from "@/lib/useDialogFocus";
import { useBackDismiss } from "@/lib/useBackDismiss";
import { useReported } from "@/lib/reportError";
import { CHROME_QUIET } from "@/lib/chrome";
import { linkClick } from "@/lib/linkClicks";

/**
 * The one workspace footprint. Every full panel — Settings, Configure Zones,
 * Projects/tags, Replay — is this size, so moving between them doesn't shift
 * the window's centre of gravity. It's the largest of the sizes they used to
 * be written at individually, so nothing reflows into less room than it had.
 * It grows with the window (polish round 1): a fixed 980×700 cut Settings' rail
 * on a laptop and was a postage stamp on a 4K screen at 100%. The cap is in rem,
 * so it grows with the interface too (T179).
 */
const WORKSPACE_SIZE = "h-[clamp(700px,86vh,90rem)] w-[clamp(980px,72vw,90rem)] short:h-full short:max-h-full short:rounded-none short:border-y-0";

/**
 * On a phone the workspace size is not a size, it is the screen (0.17.3).
 *
 * A 980×700 panel inside a 360×800 viewport was clamped to `max-w-[96vw]` and
 * then had its contents laid out for the width it asked for, so every panel
 * scrolled sideways under a floating rounded card. Full-bleed, square corners,
 * no backdrop gap: the modal *is* the screen, which is also what a phone user
 * expects a settings screen to be.
 */
const MOBILE_SIZE = "narrow:h-full narrow:max-h-full narrow:w-full narrow:max-w-full narrow:rounded-none narrow:border-0";

/** A workspace as wide as the others but as tall as its content (a floor so it never looks like a strip); the phone keeps the full screen. */
const FIT_SIZE = "h-auto min-h-[min(600px,94vh)] w-[clamp(980px,72vw,90rem)] short:max-h-full short:rounded-none short:border-y-0";

/**
 * A question-sized dialog on a phone is a bottom sheet: it sits on the bottom edge at the height of its
 * content (capped, scrolling inside), thumb-reachable, instead of a screen with one button in a corner.
 */
const SHEET_SIZE = "narrow:h-auto narrow:max-h-[92%] narrow:w-full narrow:max-w-full narrow:overflow-y-auto narrow:rounded-b-none narrow:rounded-t-xl narrow:border-x-0 narrow:border-b-0";

/**
 * Shared modal shell (0.7.3 consistency pass). Standardises the overlay, panel
 * chrome, header height/padding, and close-button placement so every modal —
 * Settings, Zone editor, Zone library, Projects — looks and behaves the same.
 *
 * Two classes of modal, chosen with `size`:
 *
 * - `"workspace"` (the default) is a full panel you work inside. It gets
 *   {@link WORKSPACE_SIZE} — one size for all of them, defined here rather
 *   than picked per caller.
 * - `"dialog"` is an answer to a single question (update prompt, import
 *   confirmation, shortcuts sheet). It sizes to its content, so the caller
 *   supplies a width via `className` and leaves the height to grow.
 *
 * `header` is the left-hand header content (a title or a row of tabs) and the
 * body is children. Clicking the backdrop or the ✕ calls `onClose`; `actions`
 * sit just left of the ✕.
 */
export function Modal({
  onClose,
  header,
  actions,
  children,
  size = "workspace",
  className = "",
}: {
  onClose: () => void;
  header: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
  size?: "workspace" | "dialog" | "fit";
  className?: string;
}) {
  // Escape closes the modal — or, if a popover inside it is open, that popover
  // first (see useDismissOnEscape).
  useDismissOnEscape(true, onClose);
  // And the phone's back gesture does the same thing, for the same layer. Every
  // modal in the app goes through this component, so this one line is what
  // makes back work in Settings, the zone editor and the rest of them.
  useBackDismiss(true, onClose);
  useLayoutEffect(() => {
    const count = (by: number) => useReported.setState((s) => ({ dialogs: s.dialogs + by }));
    count(1);
    return () => count(-1);
  }, []);
  const panelRef = useRef<HTMLDivElement>(null);
  const outside = useRef(false);
  useDialogFocus(panelRef);
  const headerId = useId();
  // Named by its title alone: a search box or tabs beside it are not part of the name.
  useLayoutEffect(() => {
    const title = document.getElementById(headerId)?.querySelector("h2");
    if (!title) return;
    title.id ||= `${headerId}-title`;
    panelRef.current?.setAttribute("aria-labelledby", title.id);
  }, [headerId]);

  // Portalled to the body (0.21): a modal opened from inside a pane (the
  // first-request viewer, a lock prompt) was inside the workspace's tiles,
  // whose own keys (F6, Ctrl+Shift+Enter) then acted on the panes behind it.
  return createPortal(
    <div
      className={`mz-overlay mz-safe-overlay fixed inset-0 z-50 flex items-center justify-center bg-black/60 ${size === "dialog" ? "narrow:items-end" : ""}`}
      // Pressed and let go outside: selecting a field's text out past the panel's edge ends in a click here too, and closed the
      // dialog with what was typed in it.
      onPointerDown={(e) => { outside.current = e.target === e.currentTarget; }}
      onClick={(e) => { if (outside.current && e.target === e.currentTarget) onClose(); }}
    >
      <div
        ref={panelRef}
        role="dialog"
        aria-modal="true"
        // Named by its header ("Settings", "Projects", a zone's name).
        aria-labelledby={headerId}
        tabIndex={-1}
        className={`flex max-h-[94vh] outline-none max-w-[96vw] flex-col rounded-xl border border-[var(--color-border)] bg-[var(--color-panel)] shadow-2xl ${size === "dialog" ? SHEET_SIZE : `${MOBILE_SIZE} ${size === "fit" ? FIT_SIZE : WORKSPACE_SIZE}`} ${className}`}
        onClick={(e) => { linkClick(e.nativeEvent); e.stopPropagation(); }}
      >
        <div className="flex h-14 short:h-11 shrink-0 items-center justify-between gap-3 border-b border-[var(--color-border)] px-5">
          <div id={headerId} className="flex min-w-0 items-center gap-2">{header}</div>
          {actions && <div className="ml-auto flex shrink-0 items-center gap-1">{actions}</div>}
          <button
            onClick={onClose}
            aria-label="Close"
            data-dialog-close=""
            className={`shrink-0 rounded-md p-1.5 ${CHROME_QUIET}`}
          >
            <X size={16} />
          </button>
        </div>
        {children}
      </div>
    </div>,
    document.body,
  );
}

/** Standard modal title text, so headings match across modals. */
export function ModalTitle({ children }: { children: ReactNode }) {
  return <h2 className="truncate text-[0.9375rem] font-semibold">{children}</h2>;
}
