import type { LayoutDocument, LayoutNode, PanelNode, SplitNode } from "@danfessler/trellis";
import { HOME_TAB, SETTINGS_TAB, EVERYTHING_TAB, SIDEBAR_TAB, allGroups, chatOf, groupOf, initialLayout, isPanelTab, isStudyTab, planOf, boardOf, goalOf, sectionOf, type DropZone, type TabGroup, type TabLayout, type TabNode } from "./tabLayout.ts";
import { sideKinds } from "./sideWidths.ts";

/**
 * The main column's layout as Trellis draws it (0.21.0), and back.
 *
 * The store keeps `TabLayout` — the tested navigate/open/close rules work on
 * it — and Trellis draws, drags, docks and floats. A tab's id is its view id,
 * so the two describe the same views; a group is a panel and keeps its id.
 */
export type TabKind = "chat" | "home" | "study" | "plan" | "board" | "goal" | "file" | "sidebar" | "section" | "settings" | "everything";
export const kindOf = (tab: string): TabKind =>
  chatOf(tab) ? "chat"
  : tab === HOME_TAB ? "home"
  : tab === SIDEBAR_TAB ? "sidebar"
  : tab === SETTINGS_TAB ? "settings"
  : tab === EVERYTHING_TAB ? "everything"
  : sectionOf(tab) ? "section"
  : isStudyTab(tab) ? "study"
  : planOf(tab) ? "plan"
  : boardOf(tab) ? "board"
  : goalOf(tab) ? "goal"
  : "file";

const panel = (g: TabGroup): PanelNode => ({ kind: "panel", id: g.id, views: g.tabs, selected: g.active });

function node(n: TabNode): LayoutNode {
  return n.kind === "group"
    ? panel(n)
    : { kind: "split", id: n.id, axis: n.dir === "row" ? "x" : "y", weights: n.sizes, children: n.children.map(node) };
}

export function toDocument(l: TabLayout): LayoutDocument {
  const empty = l.root.kind === "group" && l.root.tabs.length === 0;
  const floating = (l.floating ?? []).map((f) => ({ panel: panel(f.group), rect: f.rect, z: f.z, layer: f.layer }));
  const full = allGroups(l).some((g) => g.id === l.full && g.tabs.length);
  const tabs = [...(empty ? [] : tabsOf(l.root)), ...(l.floating ?? []).flatMap((f) => f.group.tabs)];
  return {
    schema: 1,
    root: empty ? null : node(l.root),
    floating,
    hidden: [],
    views: Object.fromEntries(tabs.map((t) => [t, { type: kindOf(t) }])),
    ...(full ? { navigation: { frame: [l.full!] } } : {}),
  };
}

const tabsOf = (n: TabNode): string[] => (n.kind === "group" ? n.tabs : n.children.flatMap(tabsOf));

function back(n: LayoutNode): TabNode | null {
  if (n.kind === "stage") return n.child ? back(n.child) : null;
  if (n.kind === "panel") return { kind: "group", id: n.id, tabs: n.views, active: n.selected };
  const kids = n.children.map(back);
  const children: TabNode[] = [];
  const sizes: number[] = [];
  kids.forEach((k, i) => { if (k) { children.push(k); sizes.push(n.weights[i] ?? 1); } });
  if (children.length === 0) return null;
  if (children.length === 1) return children[0];
  const total = sizes.reduce((a, b) => a + b, 0);
  return { kind: "split", id: n.id, dir: n.axis === "x" ? "row" : "col", children, sizes: sizes.map((s) => s / total) };
}

/** A floating window's rect (fractions of the tiles) moved and shrunk to lie wholly inside them. */
export function onScreen(r: { x: number; y: number; w: number; h: number }) {
  const w = Math.min(r.w, 1);
  const h = Math.min(r.h, 1);
  return { ...r, w, h, x: Math.min(Math.max(r.x, 0), 1 - w), y: Math.min(Math.max(r.y, 0), 1 - h) };
}

/**
 * Trellis's document as a `TabLayout`. Hidden panels come back as floating
 * windows — the app has no tray to restore them from, and a tab that vanished
 * would leave its chat unreachable from the tiles.
 */
export function fromDocument(doc: LayoutDocument, focused: string): TabLayout {
  const root = (doc.root && back(doc.root)) ?? initialLayout().root;
  const floating = [
    ...doc.floating,
    ...doc.hidden.map((h, i) => ({ panel: h.panel, rect: { x: 0.25 + i * 0.03, y: 0.2 + i * 0.03, w: 0.5, h: 0.6 }, z: 1000 + i, layer: "overlay" as const })),
  ].map((f) => ({ group: { kind: "group" as const, id: f.panel.id, tabs: f.panel.views, active: f.panel.selected }, rect: onScreen(f.rect), z: f.z, layer: f.layer }));
  const l: TabLayout = { root, focused };
  if (floating.length) l.floating = floating;
  const ids = [...(root.kind === "group" ? [root.id] : []), ...tabsGroups(root), ...floating.map((f) => f.group.id)];
  if (!ids.includes(focused)) l.focused = ids[0];
  const [full, ...more] = doc.navigation?.frame ?? [];
  if (full && !more.length && ids.includes(full)) l.full = full;
  return l;
}

/** The pane in front after the tiles changed: a tab dragged from it to another pane takes that along, as it took the focus. */
export function focusAfter(was: TabLayout, doc: LayoutDocument, view: string | null | undefined): string {
  if (!view || isPanelTab(view) || (groupOf(was, view)?.id ?? was.focused) !== was.focused) return was.focused;
  return groupOf(fromDocument(doc, was.focused), view)?.id ?? was.focused;
}

/** A share worked out from pixels and back is off in its last digit, which is not a change. */
const rounded = (k: string, v: unknown) =>
  k === "sizes" ? (v as number[]).map((x) => Math.round(x * 1e4)) : k === "sidebar" || k === "workspace" ? Math.round((v as number) * 100) : v;

/**
 * Whether two layouts have the same panes in the same places, whatever their tabs. Trellis animates every document it is
 * handed, so picking another tab ran a pane animation with nothing to move: a quarter of a second of frames, each placing,
 * styling and laying out every pane.
 */
export function samePanes(a: TabLayout, b: TabLayout): boolean {
  const bare = (l: TabLayout) => JSON.stringify([l.root, l.floating ?? []], (k, v) => (k === "tabs" || k === "active" ? undefined : rounded(k, v)));
  return bare(a) === bare(b);
}

/** Two layouts that differ only by the rounding of their shares, or not at all. */
export const sameLayout = (a: TabLayout, b: TabLayout): boolean => whole(a) === whole(b);
const whole = (l: TabLayout) => JSON.stringify({ root: l.root, focused: l.focused, floating: l.floating, sides: l.sides, full: l.full || undefined }, rounded);

const tabsGroups = (n: TabNode): string[] => (n.kind === "group" ? [n.id] : n.children.flatMap(tabsGroups));

/** The smallest share of its split a pane is resized down to from the keyboard. */
const MIN_SHARE = 0.1;

const normalised = (w: number[]) => {
  const total = w.reduce((a, b) => a + b, 0) || 1;
  return w.map((x) => x / total);
};

function swap(n: LayoutNode, s: SplitNode): LayoutNode {
  if (n.id === s.id) return s;
  if (n.kind === "split") return { ...n, children: n.children.map((c) => swap(c, s)) };
  if (n.kind === "stage" && n.child) return { ...n, child: swap(n.child, s) as SplitNode | PanelNode };
  return n;
}

/**
 * Grow (delta > 0) or shrink a docked panel from the keyboard (0.21.0), by
 * `delta` of the innermost row it is in — width is what a pane is usually
 * short of — or of the innermost column when it is in no row. The chats and
 * files beside it give or take in proportion, so their balance with each other
 * stays; with none beside it the workspace does, and the sidebar last (T259).
 */
export function resizePanel(root: LayoutNode | null, panelId: string, delta: number): LayoutNode | null {
  const path: { split: SplitNode; i: number }[] = [];
  const find = (n: LayoutNode): boolean => {
    if (n.kind === "panel") return n.id === panelId;
    if (n.kind === "stage") return !!n.child && find(n.child);
    return n.children.some((c, i) => {
      path.push({ split: n, i });
      if (find(c)) return true;
      path.pop();
      return false;
    });
  };
  if (!root || !find(root)) return root;
  const at = [...path].reverse().find((p) => p.split.axis === "x") ?? path[path.length - 1];
  if (!at) return root;
  const { split, i } = at;
  const w = normalised(split.weights);
  const kinds = split.axis === "x" ? sideKinds(split.children) : w.map(() => null);
  const others = ([null, "workspace", "sidebar"] as const).map((k) => w.map((_, j) => j).filter((j) => j !== i && kinds[j] === k)).find((g) => g.length);
  if (!others) return root;
  const room = others.reduce((a, j) => a + w[j], 0);
  const own = Math.min(Math.max(w[i] + delta, MIN_SHARE), w[i] + Math.max(0, room - MIN_SHARE * others.length));
  if (Math.abs(own - w[i]) < 1e-6) return root;
  const weights = w.map((x, j) => (j === i ? own : others.includes(j) ? (x / room) * (room + w[i] - own) : x));
  return swap(root, { ...split, weights });
}

/**
 * Even the panes out (0.21.0): in every split, what holds chats and files
 * shares what is left equally. The sidebar and the workspace sections keep
 * their widths — a third of the window each would not be an even layout but
 * a broken one.
 */
export function evenPanels(root: LayoutNode | null): LayoutNode | null {
  const even = (n: LayoutNode): LayoutNode => {
    if (n.kind === "panel") return n;
    if (n.kind === "stage") return n.child ? { ...n, child: even(n.child) as SplitNode | PanelNode } : n;
    const w = normalised(n.weights);
    const fixed = n.children.map((c) => c.kind === "panel" && c.views.length > 0 && c.views.every(isPanelTab));
    const count = fixed.filter((f) => !f).length;
    const free = 1 - w.reduce((a, x, i) => a + (fixed[i] ? x : 0), 0);
    return { ...n, children: n.children.map(even), weights: w.map((x, i) => (fixed[i] || !count ? x : free / count)) };
  };
  return root && even(root);
}

/**
 * Which tabs a crowded strip has cut off (BT 9 suggestion 3): the indexes of
 * those not wholly inside it, scrolled past at either end. Half a pixel of
 * slack, so subpixel layout does not list a tab that is in view.
 */
export function clippedTabs(strip: { left: number; right: number }, tabs: { left: number; right: number }[]): number[] {
  return tabs.flatMap((t, i) => (t.left < strip.left - 0.5 || t.right > strip.right + 0.5 ? [i] : []));
}

/**
 * The smallest a pane may be (20 Dec): wide enough for a chat's box and a readable line, tall enough for a few lines
 * under its tab bar (`h` is on top of the bar). Trellis's own 80 px left a sliver nothing fitted in. In px for an
 * interface size (the root font size, 16 at 100%), so a bigger interface gets bigger panes, not more cramped ones.
 */
export function paneMinimums(rootPx: number): { w: number; h: number } {
  const s = Number.isFinite(rootPx) && rootPx > 0 ? rootPx / 16 : 1;
  return { w: Math.round(180 * s), h: Math.round(120 * s) };
}

/**
 * A pane's tab bar for an interface size (20 Dec): Trellis's 34 px bar and 12 px tabs at 100%. Above that the text
 * grows with the rest of the window (at 125% the tabs stayed 12 px beside 17.5 px text everywhere else), and the bar
 * only by as much as the text, so it stays as tight as the panes. At least 44 px tall where the pointer is a finger, so
 * a tab is a whole touch target (the chat's own buttons there are 40 px already).
 */
export function tabBarMetrics(rootPx: number, coarse: boolean): { bar: number; font: number; tabMax: number } {
  const s = Number.isFinite(rootPx) && rootPx > 0 ? rootPx / 16 : 1;
  const font = Math.round(24 * s) / 2;
  return { bar: Math.max(Math.round(22 + font), coarse ? 44 : 0), font, tabMax: Math.round(220 * s) };
}

/**
 * Where a drop at (x, y) lands on a pane's rect: within `edge` (a share of the pane's size) of a side splits that
 * side, the middle joins the pane as a tab. The nearest side wins, so the corners split along the closer edge.
 */
export function dropZone(r: { left: number; top: number; width: number; height: number }, x: number, y: number, edge = 0.3): DropZone {
  const bx = (x - r.left) / r.width, by = (y - r.top) / r.height;
  const sides: [DropZone, number][] = [["left", bx], ["right", 1 - bx], ["top", by], ["bottom", 1 - by]];
  const [zone, d] = sides.reduce((a, b) => (b[1] < a[1] ? b : a));
  return d < edge ? zone : "center";
}

/**
 * The divider a finger or pen pressed near (20 Dec): the gap between panes is a hairline, so a coarse pointer gets
 * `reach` px either side of a divider's middle. The closest wins; null when none is in reach.
 */
export function nearDivider<T extends { axis: "x" | "y"; left: number; top: number; width: number; height: number }>(
  dividers: T[], x: number, y: number, reach: number,
): T | null {
  let best: T | null = null, bestD = reach;
  for (const d of dividers) {
    const along = d.axis === "x" ? y >= d.top && y <= d.top + d.height : x >= d.left && x <= d.left + d.width;
    if (!along) continue;
    const dist = d.axis === "x" ? Math.abs(x - (d.left + d.width / 2)) : Math.abs(y - (d.top + d.height / 2));
    if (dist <= bestD) { best = d; bestD = dist; }
  }
  return best;
}
