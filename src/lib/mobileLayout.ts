import { HOME_TAB, SETTINGS_TAB, SIDEBAR_TAB, allGroups, focusedGroup, isPanelTab, sectionOf, type TabLayout } from "./tabLayout.ts";

/**
 * The phone layout (0.21).
 *
 * Since 0.20.0 the window is a workspace of panes. A phone has room for one,
 * so below the breakpoint the app shows one tab at a time with every open tab
 * in a strip above it, and the sidebar and the workspace are drawers. The
 * layout itself is left as it is — splits, docked panels and all — so a
 * window that widens again gets its panes back exactly where they were.
 */

/** Tailwind's `md` boundary less one. */
export const PHONE_MAX_WIDTH = 767;
/** A phone on its side: 390–430px tall. A tablet on its side is 750+. */
export const PHONE_MAX_HEIGHT = 500;

/**
 * Narrow, or a touchscreen too short for panes (a phone in landscape is
 * wider than the width breakpoint, and the desktop layout at 390px tall left
 * the chat a strip between its tab bar and the composer). A short *desktop*
 * window keeps its panes: the pointer is what tells a phone from it.
 */
export function isPhone(width: number, height: number, coarse: boolean): boolean {
  return width <= PHONE_MAX_WIDTH || (coarse && height <= PHONE_MAX_HEIGHT);
}

/** The same line as a media query, for CSS and `matchMedia`. The `narrow:`
 *  variant in styles.css spells it out again and must not drift. */
export const NARROW_QUERY = `(max-width: ${PHONE_MAX_WIDTH}px), (max-height: ${PHONE_MAX_HEIGHT}px) and (pointer: coarse)`;

let coarse: MediaQueryList | undefined;
export function phoneNow(): boolean {
  if (typeof window === "undefined") return false;
  // One query kept: asking matchMedia afresh was a measurable part of every click on a chat.
  return isPhone(window.innerWidth, window.innerHeight, (coarse ??= window.matchMedia("(pointer: coarse)")).matches);
}

/** The board's own line is lower: a narrow window on a computer keeps the tools; a phone, upright or on its side, has the one bar. */
export const BOARD_PHONE_QUERY = `(max-width: 640px), (max-height: ${PHONE_MAX_HEIGHT}px) and (pointer: coarse)`;
export const boardPhone = () => phoneNow() && (window.innerWidth <= 640 || (coarse!.matches && window.innerHeight <= PHONE_MAX_HEIGHT));

/**
 * What a phone shows: every open tab but the panels, in order, and the one
 * on screen — the focused pane's tab, so a phone opens where the window was.
 * Settings is left out: on a phone it is the full-screen dialog.
 */
export function phonePane(l: TabLayout): { tabs: string[]; active: string } {
  const shown = (t: string) => !!t && !isPanelTab(t) && t !== SETTINGS_TAB;
  const tabs = allGroups(l).flatMap((g) => g.tabs).filter(shown);
  const g = focusedGroup(l);
  const active = shown(g.active) ? g.active : g.tabs.find(shown) ?? tabs[0] ?? HOME_TAB;
  return { tabs, active };
}

/**
 * The panels the layout holds that are not on screen: on a phone the sidebar
 * and the workspace are drawers, so a docked one is folded behind its toggle
 * unless its drawer is out. Reported with the layout, so GET /api/layout does
 * not name a section "active" that nobody can see.
 */
export function foldedPanels(
  l: TabLayout,
  phone: boolean,
  out: { sidebarOpen: boolean; workspaceOpen: boolean },
): ("sidebar" | "workspace")[] {
  if (!phone) return [];
  const tabs = allGroups(l).flatMap((g) => g.tabs);
  const folded: ("sidebar" | "workspace")[] = [];
  if (tabs.includes(SIDEBAR_TAB) && !out.sidebarOpen) folded.push("sidebar");
  if (tabs.some((t) => sectionOf(t) !== null) && !out.workspaceOpen) folded.push("workspace");
  return folded;
}

/**
 * The tabs the back gesture returns to, oldest first, once `to` is on screen after `from`. Each once, so going to and fro
 * between two takes one press to leave, not ten; a closed one is dropped, but home (which a chat replaces as it starts) stays.
 */
export function cameFrom(came: string[], from: string, to: string, tabs: string[]): string[] {
  const back = came.at(-1) === to;
  return [...came, ...(back ? [] : [from])].filter((t, i, all) => t !== to && (t === HOME_TAB || tabs.includes(t)) && all.lastIndexOf(t) === i);
}

/** A drawer goes at the first tap of a double tap: the second must not press what was under it. */
export function dropTaps(ms = 400, on: EventTarget = window) {
  const drop = (e: Event) => { e.preventDefault(); e.stopPropagation(); };
  for (const t of ["mousedown", "click"]) on.addEventListener(t, drop, true);
  setTimeout(() => { for (const t of ["mousedown", "click"]) on.removeEventListener(t, drop, true); }, ms);
}
