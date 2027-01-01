// The three places a memory can live (30 Nov): the app (every chat), a project
// (its chats), a chat (only that conversation). The Memory Manager groups by
// them and offers moves between them.
import type { Memory } from "./types";

type Named = { id: string; name: string };
type Titled = { id: string; title: string };

export const scopeKey = (scope: Memory["scope"], scopeId: string | null) =>
  scope === "global" ? "global:" : `${scope}:${scopeId ?? ""}`;

/** A project deleted here leaves its memories; a phone and a computer share memories, not projects. Nothing stored says which it
 *  was, so the words are true of both. */
const NOT_HERE = "not on this device";

export function scopeLabel(m: Pick<Memory, "scope" | "scopeId">, projects: Named[], chats: Titled[]): string {
  if (m.scope === "global") return "App · every chat";
  if (m.scope === "project") return `Project · ${projects.find((p) => p.id === m.scopeId)?.name ?? NOT_HERE}`;
  return `Chat · ${chats.find((c) => c.id === m.scopeId)?.title ?? NOT_HERE}`;
}

export interface MemoryGroup {
  key: string;
  label: string;
  memories: Memory[];
}

/** App first, then projects, then chats, each by name; within a group the
 *  order given is kept (pinned first, or best search match first). */
export function groupMemories(memories: Memory[], projects: Named[], chats: Titled[]): MemoryGroup[] {
  const groups = new Map<string, MemoryGroup>();
  for (const m of memories) {
    const key = scopeKey(m.scope, m.scopeId);
    let g = groups.get(key);
    if (!g) groups.set(key, (g = { key, label: scopeLabel(m, projects, chats), memories: [] }));
    g.memories.push(m);
  }
  const rank = (k: string) => (k.startsWith("global:") ? 0 : k.startsWith("project:") ? 1 : 2);
  return [...groups.values()].sort((a, b) => rank(a.key) - rank(b.key) || a.label.localeCompare(b.label));
}

export interface MoveTarget {
  value: string;
  label: string;
  scope: Memory["scope"];
  scopeId: string | null;
}

/** Where a memory can go: the app, any project, or the chat it belongs to or
 *  was remembered in (not every chat: that list is long, and a fact rarely
 *  belongs to a conversation other than the one it came from). The current
 *  place is always among them. */
export function moveTargets(m: Memory, projects: Named[], chats: Titled[]): MoveTarget[] {
  const out: MoveTarget[] = [{ value: scopeKey("global", null), label: "App · every chat", scope: "global", scopeId: null }];
  for (const p of projects) {
    out.push({ value: scopeKey("project", p.id), label: `Project · ${p.name}`, scope: "project", scopeId: p.id });
  }
  if (m.scope === "project" && !projects.some((p) => p.id === m.scopeId)) {
    out.push({ value: scopeKey("project", m.scopeId), label: scopeLabel(m, projects, chats), scope: "project", scopeId: m.scopeId });
  }
  const chatIds = [m.scope === "chat" ? m.scopeId : null, m.originChatId ?? null];
  for (const id of new Set(chatIds.filter((x): x is string => !!x))) {
    const known = chats.find((c) => c.id === id);
    if (!known && id !== m.scopeId) continue;
    out.push({ value: scopeKey("chat", id), label: `Chat · ${known?.title ?? NOT_HERE}`, scope: "chat", scopeId: id });
  }
  return out;
}

// ─── Topics ──────────────────────────────────────────────────────────────────
// A topic is a memory with a title; its content is a short summary. Facts and
// topics sit under a topic of the same scope (`parentId`).

export const isTopic = (m: Memory) => m.title != null;

export interface TopicNode {
  topic: Memory;
  topics: TopicNode[];
  facts: Memory[];
  /** Facts in its whole subtree. */
  count: number;
  /** Something under it changed after its summary was written. */
  stale: boolean;
}

export interface MemoryTree {
  topics: TopicNode[];
  facts: Memory[];
}

/** One scope's memories as a tree: topics by title, facts in the order given.
 *  A row whose topic isn't in the list (hidden, or gone) sits at the top. */
export function treeOf(memories: Memory[]): MemoryTree {
  const topicIds = new Set(memories.filter(isTopic).map((m) => m.id));
  const under = new Map<string, Memory[]>();
  for (const m of memories) {
    const key = m.parentId && m.parentId !== m.id && topicIds.has(m.parentId) ? m.parentId : "", l = under.get(key);
    if (l) l.push(m); else under.set(key, [m]);
  }
  const build = (key: string, path: Set<string>): MemoryTree => {
    const here = under.get(key) ?? [];
    const topics = here
      .filter((t) => isTopic(t) && !path.has(t.id))
      .map((t): TopicNode => {
        const sub = build(t.id, new Set([...path, t.id]));
        return {
          topic: t,
          ...sub,
          count: sub.facts.length + sub.topics.reduce((n, c) => n + c.count, 0),
          stale: (under.get(t.id) ?? []).some((c) => c.updatedAt > t.updatedAt) || (t.contentsChangedAt ?? 0) > t.updatedAt,
        };
      })
      .sort((a, b) => (a.topic.title ?? "").localeCompare(b.topic.title ?? ""));
    return { topics, facts: here.filter((m) => !isTopic(m)) };
  };
  return build("", new Set());
}

/** By id, and the topics of each place: made once for a list, since every row asks. */
const indexed = new WeakMap<Memory[], { byId: Map<string, Memory>; topics: Map<string, Memory[]> }>();
function indexOf(all: Memory[]) {
  let i = indexed.get(all);
  if (!i) {
    i = { byId: new Map(all.map((x) => [x.id, x])), topics: new Map() };
    for (const t of all.filter(isTopic)) { const key = scopeKey(t.scope, t.scopeId), l = i.topics.get(key); if (l) l.push(t); else i.topics.set(key, [t]); }
    indexed.set(all, i);
  }
  return i;
}

/** "Release › Signing": the topics `m` sits under, among `all`. */
export function breadcrumb(m: Memory, all: Memory[]): string {
  const { byId } = indexOf(all);
  const names: string[] = [];
  let p = m.parentId ? byId.get(m.parentId) : undefined;
  while (p && isTopic(p) && names.length < all.length) {
    names.unshift(p.title ?? "");
    p = p.parentId ? byId.get(p.parentId) : undefined;
  }
  return names.join(" › ");
}

/** Topics in `m`'s scope it may be filed under: not itself, nor a topic of its own. */
function topicsFor(m: Memory, all: Memory[]): Memory[] {
  const { byId, topics } = indexOf(all);
  const inside = (t: Memory) => {
    for (let p: Memory | undefined = t, i = 0; p && i <= all.length; p = p.parentId ? byId.get(p.parentId) : undefined, i++) {
      if (p.id === m.id) return true;
    }
    return false;
  };
  const here = topics.get(scopeKey(m.scope, m.scopeId)) ?? [];
  return isTopic(m) ? here.filter((t) => !inside(t)) : here;
}

/** Whether there is any, without naming them all. */
export const canBeFiled = (m: Memory, all: Memory[]) => topicsFor(m, all).length > 0;

/** Those topics by path. */
export function topicOptions(m: Memory, all: Memory[]): { id: string; label: string }[] {
  return topicsFor(m, all)
    .map((t) => ({ id: t.id, label: [breadcrumb(t, all), t.title].filter(Boolean).join(" › ") }))
    .sort((a, b) => a.label.localeCompare(b.label));
}
