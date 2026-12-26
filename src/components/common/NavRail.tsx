import { useRef, type ReactNode } from "react";
import { rovingKeyDown } from "@/lib/keyboard";
import { useStripSnap } from "@/lib/useStripSnap";

/**
 * The left rail of a workspace panel — Settings and Configure Zones (0.18.1).
 *
 * They were two rails for one pattern: Settings a quiet list of icon + label
 * rows, Configure Zones a tinted column of bordered buttons and 28px zone
 * tiles. Clicking from one to the other looked like changing apps. One rail,
 * written once.
 *
 * On a narrow screen the rail becomes a horizontally scrolling strip along the
 * top (0.17.3) — the one part of the panel that has to stay reachable from
 * every pane, kept visible without a second navigation concept to learn.
 *
 * From the keyboard (0.21) the rail is one Tab stop, the page on screen, and
 * the arrows (Home, End) step through the pages, opening each as they go
 * the way tabs do. Rows that are not `NavItem`s keep their own keys.
 */
export function NavRail({ children }: { children: ReactNode }) {
  const ref = useRef<HTMLElement>(null);
  // In the narrow strip the page on screen may be past the edge: it is brought near the middle.
  useStripSnap(ref, "[data-nav-item]", "[aria-current]:not([data-nav-parent])");
  return (
    <nav
      ref={ref}
      onKeyDown={(e) => rovingKeyDown(e, "[data-nav-item]", { select: true })}
      className="mz-strip mz-fade-end flex w-52 shrink-0 flex-col gap-px overflow-y-auto border-r border-[var(--color-border)] p-2 pb-0 text-sm narrow:w-full narrow:pb-2 narrow:flex-none narrow:flex-row narrow:overflow-x-auto narrow:overflow-y-hidden narrow:border-r-0 narrow:border-b">
      {children}
    </nav>
  );
}

/** A heading in the rail. Hidden in the narrow strip, where it would read as another tab. */
export function NavGroup({ label }: { label: string }) {
  return (
    <div className="mt-1 px-2 pb-0.5 pt-1 text-2xs font-semibold text-[var(--color-text-muted)] first:mt-0 narrow:hidden">
      {label}
    </div>
  );
}

/** Row classes, exported for rows that carry more than an icon and a label. */
export function navItemClass(active: boolean): string {
  return `flex w-full items-center gap-2 rounded px-2 py-1 text-left narrow:w-auto narrow:shrink-0 narrow:whitespace-nowrap narrow:px-3 narrow:py-2 coarse:min-h-10 ${
    active
      ? "bg-[var(--color-panel-hover)] text-[var(--color-text)]"
      : "text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"
  }`;
}

export function NavItem({
  active, icon, label, onClick, parent,
}: {
  active: boolean; icon: ReactNode; label: string; onClick: () => void;
  /** Its own items are listed after it: in the narrow strip only the one of those in front is filled in. */
  parent?: boolean;
}) {
  return (
    <button
      data-nav-parent={(active && parent) || undefined}
      onClick={() => {
        onClick();
        // Zones draws the rail itself, so moving to or from it remounts the
        // rail and drops focus on the body; put it back on this page.
        requestAnimationFrame(() => {
          if (document.activeElement && document.activeElement !== document.body) return;
          document.querySelector<HTMLElement>(`[data-nav-item="${CSS.escape(label)}"]`)?.focus();
        });
      }}
      data-nav-item={label}
      aria-current={active ? "page" : undefined}
      // The page in front is one of its items: that one takes the focus (and its ring), not this.
      tabIndex={active && !parent ? 0 : -1}
      className={navItemClass(active)}
    >
      {icon}
      {label}
    </button>
  );
}
