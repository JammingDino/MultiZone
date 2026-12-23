import { SIDEBAR_TAB, isPanelTab, type SideWidths, type TabLayout } from "./tabLayout.ts";

/**
 * The side columns' own widths (T259). The sidebar and the workspace sections keep a width in rem while the window, or
 * what is beside them, changes; the chats, boards and files share the rest. Trellis lays every row out with `sideRow`
 * (scripts/trellis-patch.ts puts it there), so a window being resized has the same rule on every frame.
 */
export const SIDE_DEFAULT: Required<SideWidths> = { sidebar: 18, workspace: 26 };
/** The narrowest the sidebar is made for lack of room. The user may drag it narrower. */
export const SIDEBAR_LEAST = 15;
/** What the workspace leaves the chats before it gives way. */
const CHATS_ROOM = 30;

export type SideKind = "sidebar" | "workspace" | null;
/** A Trellis node or one of ours. */
type Node = { kind: string; views?: string[]; tabs?: string[]; children?: Node[]; child?: Node };
const tabsIn = (n: Node): string[] => n.views ?? n.tabs ?? (n.children ?? (n.child ? [n.child] : [])).flatMap(tabsIn);

/** What each child of a row is: a side column holds only panels, and the one with the sidebar in it goes by that. */
export function sideKinds(children: Node[]): SideKind[] {
  const kinds = children.map((c): SideKind => {
    const tabs = tabsIn(c);
    return !tabs.length || !tabs.every(isPanelTab) ? null : tabs.includes(SIDEBAR_TAB) ? "sidebar" : "workspace";
  });
  // Only side columns (the chats float, say): the workspace fills the row.
  return kinds.includes(null) ? kinds : kinds.map((k) => (k === "workspace" ? null : k));
}

/** The widths in px, each with the gap a pane's share includes. */
export type SideRule = { sidebar: number; workspace: number; least: number; room: number };
export const sideRule = (w: Required<SideWidths>, rootPx: number, gap: number): SideRule => ({
  sidebar: w.sidebar * rootPx + gap,
  workspace: w.workspace * rootPx + gap,
  least: Math.min(w.sidebar, SIDEBAR_LEAST) * rootPx + gap,
  room: CHATS_ROOM * rootPx,
});

const sum = (w: number[]) => w.reduce((a, b) => a + b, 0);

/**
 * The widths of a row's children, or null for a row with no side column (Trellis's own sharing out). The sidebar has its
 * width unless the others are at their smallest. The workspace's columns together have theirs while the chats have
 * `room`; then they give way, down to the share of what the sidebar leaves that they last had, or their smallest.
 */
export function sideRow(
  total: number, weights: number[], mins: number[], children: Node[], rule: SideRule,
  distribute: (total: number, weights: number[], mins: number[]) => number[],
): number[] | null {
  const kinds = sideKinds(children);
  if (!kinds.includes(null) || kinds.every((k) => k === null)) return null;
  const of = (w: number[], k: SideKind) => w.filter((_, i) => kinds[i] === k);
  const least = sum(of(mins, null)), wsLeast = sum(of(mins, "workspace"));
  const sidebar = kinds.includes("sidebar") ? Math.min(Math.max(rule.sidebar, sum(of(mins, "sidebar"))), total - least - wsLeast) : 0;
  const rest = total - sidebar;
  let workspace = 0;
  if (kinds.includes("workspace")) {
    const own = sum(of(weights, "workspace")), share = own / (own + sum(of(weights, null)));
    workspace = Math.min(Math.max(Math.min(rule.workspace, Math.max(rest - rule.room, rest * share)), wsLeast), rest - least);
  }
  const widths: Record<string, number[]> = {
    sidebar: [sidebar],
    workspace: distribute(workspace, of(weights, "workspace"), of(mins, "workspace")),
    null: distribute(rest - workspace, of(weights, null), of(mins, null)),
  };
  return kinds.map((k) => widths[String(k)].shift()!);
}

/** The share of the window's row each kind of side column has; none where the window is not one row. */
function shares(l: TabLayout): SideWidths {
  const r = l.root, out: SideWidths = {};
  if (r.kind !== "split" || r.dir !== "row") return out;
  const total = sum(r.sizes);
  sideKinds(r.children).forEach((k, i) => { if (k) out[k] = (out[k] ?? 0) + r.sizes[i] / total; });
  return out;
}

const toRem = (share: number, windowPx: number, rootPx: number) => Math.round((share * windowPx * 1000) / rootPx) / 1000;

/**
 * The widths a layout from before they were kept is shown at in this window: its shares, of at most 120 rem (T179). A
 * sidebar nobody made narrower than it starts out (a fifth) gets at least the usual width, or one that a small window had
 * squeezed that day would stay so in every window.
 */
export function widthsShown(l: TabLayout, windowPx: number, rootPx: number): Required<SideWidths> {
  const s = shares(l), px = Math.min(windowPx, 120 * rootPx);
  return {
    sidebar: s.sidebar ? Math.max(s.sidebar > 0.195 ? SIDE_DEFAULT.sidebar : SIDEBAR_LEAST, toRem(s.sidebar, px, rootPx)) : SIDE_DEFAULT.sidebar,
    workspace: s.workspace ? toRem(s.workspace, px, rootPx) : SIDE_DEFAULT.workspace,
  };
}

/**
 * The widths a layout set over the API asks for. It takes shares as well: a changed share of a side column is a new width
 * unless `sides` changed too, and a layout that says nothing new about a column leaves its width alone.
 */
export function widthsAsked(next: TabLayout, cur: TabLayout, windowPx: number, rootPx: number): SideWidths {
  const want = shares(next), had = shares(cur);
  const one = (k: keyof SideWidths) => {
    const given = next.sides?.[k], was = cur.sides?.[k];
    const w = want[k], h = had[k];
    const moved = w !== undefined && (h === undefined ? given === undefined : Math.abs(w - h) > 1e-3);
    return given !== undefined && (given !== was || !moved) ? given : moved ? toRem(w!, windowPx, rootPx) : was;
  };
  return { sidebar: one("sidebar"), workspace: one("workspace") };
}
