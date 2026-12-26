/**
 * The tabs closed last, for Ctrl+Shift+T: each with the layout it was closed from, so it goes back where it was, in its
 * place in the strip or as the pane it had to itself. Ids only, in this window's memory.
 */
import { allGroups, floatTab, groupOf, groups, HOME_TAB, isPanelTab, openTab, type TabGroup, type TabLayout, type TabNode } from "./tabLayout.ts";
import { samePanes } from "./trellisLayout.ts";

export type Closed = { tabs: string[]; was: TabLayout; after: TabLayout };

const MOST = 25;
const tabsIn = (l: TabLayout) => allGroups(l).flatMap((g) => g.tabs);

/** What a change from `was` to `now` closed, if it did: tabs that only gave way to another (the next chat in the same tab) didn't close. */
export function closedBy(was: TabLayout, now: TabLayout): string[] {
  const before = new Set(tabsIn(was)), after = new Set(tabsIn(now));
  if ([...after].some((t) => !before.has(t) && t !== HOME_TAB)) return [];
  return [...before].filter((t) => !after.has(t) && t !== HOME_TAB && !isPanelTab(t));
}

export const pushClosed = (all: Closed[], c: Closed): Closed[] => [...all.slice(1 - MOST), c];

/** `tab` back among `now`: after the nearest of the tabs that were on its left. */
function insert(now: string[], was: string[], tab: string): string[] {
  const left = was.slice(0, was.indexOf(tab)).reverse().find((t) => now.includes(t));
  const at = left === undefined ? 0 : now.indexOf(left) + 1;
  return [...now.slice(0, at), tab, ...now.slice(at)];
}

const mapped = (n: TabNode, fn: (g: TabGroup) => TabGroup): TabNode => (n.kind === "group" ? fn(n) : { ...n, children: n.children.map((c) => mapped(c, fn)) });

/** The tree without its empty groups, a split left with one child replaced by it. */
function pruned(n: TabNode): TabNode | null {
  if (n.kind === "group") return n.tabs.length ? n : null;
  const kept = n.children.map((c, i) => [pruned(c), n.sizes[i]] as const).filter((c): c is readonly [TabNode, number] => !!c[0]);
  if (kept.length < 2) return kept[0]?.[0] ?? null;
  const total = kept.reduce((a, c) => a + c[1], 0);
  return { ...n, children: kept.map((c) => c[0]), sizes: kept.map((c) => c[1] / total) };
}

/** Beside the pane it stood next to, on the same side, with the share the two had. Null: none of those is left. */
function beside(l: TabLayout, was: TabLayout, tab: string): TabLayout | null {
  const g = groupOf(was, tab)!;
  let split: { dir: "row" | "col"; share: number; before: boolean; by: string[] } | null = null;
  const find = (n: TabNode): boolean => {
    if (n.kind === "group") return n.id === g.id;
    const i = n.children.findIndex(find);
    if (i < 0) return false;
    if (!split) {
      const j = i > 0 ? i - 1 : 1;
      split = { dir: n.dir, share: n.sizes[i] / (n.sizes[i] + n.sizes[j]), before: i === 0, by: groups(n.children[j]).map((x) => x.id) };
    }
    return true;
  };
  find(was.root);
  const s = split as { dir: "row" | "col"; share: number; before: boolean; by: string[] } | null;
  const next = s && groups(l.root).find((x) => s.by.includes(x.id) && x.tabs.length > 0);
  if (!s || !next) return null;
  const fresh: TabGroup = { ...g, tabs: [tab], active: tab };
  const put = (n: TabNode): TabNode => {
    if (n.kind === "group") return n.id !== next.id ? n : { kind: "split", id: `s-${g.id}`, dir: s.dir, children: s.before ? [fresh, n] : [n, fresh], sizes: s.before ? [s.share, 1 - s.share] : [1 - s.share, s.share] };
    const at = n.children.findIndex((c) => c.kind === "group" && c.id === next.id);
    if (at < 0 || n.dir !== s.dir) return { ...n, children: n.children.map(put) };
    const children = [...n.children], sizes = [...n.sizes], own = sizes[at] * s.share;
    sizes[at] -= own;
    children.splice(s.before ? at : at + 1, 0, fresh);
    sizes.splice(s.before ? at : at + 1, 0, own);
    return { ...n, children, sizes };
  };
  return { ...l, root: put(l.root), focused: g.id };
}

/** `l` with those of `c`'s tabs that `may` come back where they were, and in front. */
export function reopened(l: TabLayout, c: Closed, may: (tab: string) => boolean): TabLayout {
  const tabs = c.tabs.filter((t) => may(t) && !groupOf(l, t));
  if (!tabs.length) return l;
  const now = new Map(allGroups(l).map((g) => [g.id, g])), before = new Set(allGroups(c.was).map((g) => g.id));
  // Nothing moved since: the panes as they were, holding what they hold now.
  if (samePanes(l, c.after) && [...now.values()].every((g) => before.has(g.id) || g.tabs.every((t) => t === HOME_TAB))) {
    const back = (g: TabGroup): TabGroup => {
      const here = now.get(g.id), mine = g.tabs.filter((t) => tabs.includes(t));
      const all = mine.reduce((list, t) => insert(list, g.tabs, t), here?.tabs ?? []);
      return { ...g, tabs: all, active: mine.includes(g.active) ? g.active : mine[0] ?? here?.active ?? "" };
    };
    const root = pruned(mapped(c.was.root, back));
    const floating = (c.was.floating ?? []).map((f) => ({ ...f, group: back(f.group) })).filter((f) => f.group.tabs.length);
    if (root) return { ...l, root, floating: floating.length ? floating : undefined, focused: groupOf(c.was, tabs[0])!.id };
  }
  return tabs.reduce((cur, tab) => {
    const g = groupOf(c.was, tab)!, here = allGroups(cur).find((x) => x.id === g.id);
    if (here) {
      const back = (x: TabGroup) => (x.id === g.id ? { ...x, tabs: insert(x.tabs, g.tabs, tab), active: tab } : x);
      return { ...cur, root: mapped(cur.root, back), ...(cur.floating ? { floating: cur.floating.map((f) => ({ ...f, group: back(f.group) })) } : {}), focused: g.id };
    }
    const float = c.was.floating?.find((f) => f.group.id === g.id);
    return float ? floatTab(cur, tab, float.rect) : beside(cur, c.was, tab) ?? openTab(cur, tab);
  }, l);
}

/** The last closing that still has something to give back: the layout with it, and the closings left. Null: there is none. */
export function reopenLast(all: Closed[], l: TabLayout, may: (tab: string) => boolean): { layout: TabLayout; rest: Closed[] } | null {
  for (let i = all.length - 1; i >= 0; i--) {
    const layout = reopened(l, all[i], may);
    if (layout !== l) return { layout, rest: all.slice(0, i) };
  }
  return null;
}
