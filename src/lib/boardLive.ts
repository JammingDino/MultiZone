// Live shared boards (docs/LIVE_SHARING.md, phase 2): how two people's edits to one board merge.
// Every item carries `u`, an id of its own. A save names the board's `updatedAt` it was made from
// (`baseRev`); the server refuses it if someone saved since, and the client merges what is there now
// with its own changes (a three-way merge, item by item and field by field) and saves again. Undo uses
// the same merge, so it takes back only your own edit, whatever others did since.
import type { BoardChat, BoardFrame, BoardItem } from "./types.ts";
import { onPage, type BoardPage } from "./boardPages.ts";
import { relink } from "./board.ts";

type Rec = Record<string, unknown>;

const newU = () => Math.random().toString(36).slice(2, 10) + Math.random().toString(36).slice(2, 6);

/** Every item with a `u` of its own: none, or a copy's twin (a paste), gets a new one. The same array when nothing changed. */
export function withIds(items: BoardItem[]): BoardItem[] {
  const seen = new Set<string>();
  let out: BoardItem[] | null = null;
  items.forEach((it, i) => {
    if (it.u && !seen.has(it.u)) { seen.add(it.u); return; }
    const u = newU();
    seen.add(u);
    (out ??= items.slice())[i] = { ...it, u };
  });
  return out ?? items;
}

const same = (a: unknown, b: unknown) => a === b || JSON.stringify(a) === JSON.stringify(b);
/** The same items, by reference: cheap on a board of pictures; a false "changed" only costs a save. */
export const sameList = <T,>(a: T[], b: T[]) => a.length === b.length && a.every((x, i) => x === b[i]);

/** One item changed by both sides: each field I changed is mine, every other field is theirs. */
export function mergeItem(base: BoardItem, mine: BoardItem, theirs: BoardItem): BoardItem {
  const b = base as unknown as Rec, m = mine as unknown as Rec, out: Rec = { ...(theirs as unknown as Rec) };
  for (const k of new Set([...Object.keys(b), ...Object.keys(m)])) {
    if (same(m[k], b[k])) continue;
    if (m[k] === undefined) delete out[k];
    else out[k] = m[k];
  }
  return out as unknown as BoardItem;
}

/**
 * Three-way merge of a board's items: `base` is what I last had from the server, `mine` what I have now,
 * `theirs` what the server has now. Both sides' additions stay; a deletion on either side wins over an edit
 * on the other; an item both changed merges field by field (the same field changed by both: mine, the later save).
 * Order is theirs, with what I added after the item it followed in mine (and after what they added there).
 * A change of drawing order I made (what both of us still have) is carried over; if only they reordered, theirs stands.
 */
export function merge3(base: BoardItem[], mine: BoardItem[], theirs: BoardItem[]): BoardItem[] {
  const B = new Map(base.filter((i) => i.u).map((i) => [i.u!, i]));
  const M = new Map(mine.filter((i) => i.u).map((i) => [i.u!, i]));
  const T = new Set(theirs.map((i) => i.u).filter(Boolean));
  // What I added, each under the u of the item before it in mine ("" for the very start).
  const added = new Map<string, BoardItem[]>();
  let prev = "";
  for (const it of mine) {
    const isNew = !it.u || (!B.has(it.u) && !T.has(it.u));
    if (isNew) { const l = added.get(prev) ?? []; l.push(it); added.set(prev, l); }
    else prev = it.u!;
  }
  const out: BoardItem[] = [...(added.get("") ?? [])];
  added.delete("");
  // Mine go after the item they followed and after anything they added right there too: the later save on top.
  let pending: BoardItem[] = [];
  for (const t of theirs) {
    const u = t.u;
    const b = u ? B.get(u) : undefined, m = u ? M.get(u) : undefined;
    if (b) { out.push(...pending); pending = []; }
    if (!(b && !m)) out.push(b && m && m !== b && !same(m, b) ? mergeItem(b, m, t) : t); // else I deleted it
    if (u && added.has(u)) { pending.push(...added.get(u)!); added.delete(u); }
  }
  out.push(...pending);
  // Additions whose anchor is gone from theirs (deleted there, or one of my own additions placed already).
  for (const l of added.values()) out.push(...l);
  // I changed the drawing order of what we both still have (bring to front): that order is mine, whatever they added around it.
  const common = (l: BoardItem[]) => l.filter((i) => i.u && B.has(i.u) && M.has(i.u) && T.has(i.u)).map((i) => i.u!);
  return same(common(mine), common(base)) ? out : reorder(out, (i) => i.u, common(mine));
}

/**
 * A board just shared: the app gave each of its items a `u`. `base` and `mine` with those names for the items that had
 * none, so the three can be merged: an item is the one that is the same but for the name. One no longer there is in neither.
 */
export function named(base: BoardItem[], mine: BoardItem[], theirs: BoardItem[]): [BoardItem[], BoardItem[]] {
  const here = new Set(theirs), bare = base.filter((it) => !it.u && !here.has(it));
  if (!bare.length || !theirs.some((it) => it.u)) return [base, mine];
  const by = new Map<string, BoardItem[]>();
  for (const it of theirs) if (it.u) { const k = keyOf({ ...it, u: undefined }), l = by.get(k); if (l) l.push(it); else by.set(k, [it]); }
  const now = new Map(bare.map((it) => [it, by.get(keyOf(it))?.shift()]));
  const name = (l: BoardItem[]) => l.flatMap((it) => (now.has(it) ? now.get(it) ?? [] : [it]));
  return [name(base), name(mine)];
}

/** Where `it` is now in a list that may have changed since it was taken: itself, its shared name, or one just like it. -1: gone. */
export function indexOfItem(items: BoardItem[], it: BoardItem): number {
  const i = items.indexOf(it);
  return i >= 0 ? i : items.findIndex((x) => (it.u ? x.u === it.u : keyOf(x) === keyOf(it)));
}

/** An item as text, whatever order its fields are kept in (the app's database keeps its own), and to a millionth: the app reads a number of many digits back with its last one changed now and then. */
export function keyOf(v: unknown): string {
  if (!v || typeof v !== "object") return JSON.stringify(tidy(v));
  let k = keys.get(v);
  if (k === undefined) keys.set(v, (k = JSON.stringify(tidy(v)))); // an item is never changed in place, and a full board has 10,000 to tell apart at every merge
  return k;
}
const keys = new WeakMap<object, string>();
const tidy = (x: unknown): unknown => (typeof x === "number" ? Math.round(x * 1e6) / 1e6 : Array.isArray(x) ? x.map(tidy) : x && typeof x === "object" ? Object.fromEntries(Object.entries(x).sort(([a], [b]) => (a < b ? -1 : 1)).map(([k, y]) => [k, tidy(y)])) : x);
export const tally = (keys: string[]) => { const m = new Map<string, number>(); for (const k of keys) m.set(k, (m.get(k) ?? 0) + 1); return m; };
export const take = (m: Map<string, number>, k: string) => { const n = m.get(k) ?? 0; if (n) m.set(k, n - 1); return n > 0; };

/**
 * The same three-way merge for a board that is not shared, whose items carry no `u` and are told apart by what they hold:
 * another window or an agent saved while this one was being drawn on. What either side added stays, what either took away
 * goes; an item both changed is kept both ways, so no work is lost; the very same item added by both is one (a save of
 * mine that landed, but whose answer was lost). Mine keep their order, with theirs on top.
 */
export function mergePlain(base: BoardItem[], mine: BoardItem[], theirs: BoardItem[]): BoardItem[] {
  const B = base.map(keyOf), T = theirs.map(keyOf), left = tally(T), known = tally(B);
  const gone = tally(B.filter((k) => !take(left, k))); // what they took away, or changed
  const out = mine.filter((it) => !take(gone, keyOf(it)));
  const mineOnly = tally(B), both = tally(mine.map(keyOf).filter((k) => !take(mineOnly, k))); // what I added
  theirs.forEach((it, i) => { if (!take(known, T[i]!) && !take(both, T[i]!)) out.push(it); });
  return out;
}

/**
 * `mergePlain`, for when most of `theirs` is the very objects of `base` (read as what changed: lib/boardPages.ts applySteps):
 * what stayed is told by identity, and only what differs is written out to be compared. On a board of 10,000 strokes that
 * is a handful of items, not 30,000. An item they wrote again just as it was (another spelling of the same) counts as kept.
 */
export function mergeKnown(base: BoardItem[], mine: BoardItem[], theirs: BoardItem[]): BoardItem[] {
  const B = new Set(base), T = new Set(theirs), M = new Set(mine);
  const gone = base.filter((it) => !T.has(it)), fresh = theirs.filter((it) => !B.has(it));
  const left = tally(fresh.map(keyOf)), lost = tally(gone.map(keyOf).filter((k) => !take(left, k))); // what they took away, or changed
  const out = mine.filter((it) => (B.has(it) && T.has(it)) || !take(lost, keyOf(it)));
  const both = tally(mine.filter((it) => !B.has(it)).map(keyOf)); // what I added
  for (const it of base) if (!M.has(it)) take(both, keyOf(it));
  const known = tally(gone.map(keyOf));
  for (const it of fresh) { const k = keyOf(it); if (!take(known, k) && !take(both, k)) out.push(it); }
  return out;
}

/** `a` without what is in `b` (twins are counted). */
const without = (a: BoardItem[], b: BoardItem[]) => { const m = tally(b.map(keyOf)); return a.filter((it) => !take(m, keyOf(it))); };

/**
 * `base` with what `theirs` shows was done of `tried`, a save of mine no answer came to. Merged from the board before it, an
 * item moved again since it went would be there twice, and one rubbed out since would come back. An item with a name (`u`) that
 * they changed or deleted meanwhile is not one I did: a deletion of mine came only if no item has that name, a change only if
 * theirs has it, whatever else they did to the item, and an addition if they have the name at all.
 */
export function landed(base: BoardItem[], tried: BoardItem[], theirs: BoardItem[]): BoardItem[] {
  const came = tally(without(theirs, base).map(keyOf)), went = tally(without(base, theirs).map(keyOf));
  const added = without(tried, base), gone = without(base, tried);
  const exact = new Set(added.filter((it) => take(came, keyOf(it))));
  const byName = (l: Iterable<BoardItem>) => new Map([...l].flatMap((it) => (it.u ? [[it.u, it] as const] : []))), was = byName(base), now = byName(theirs), met = byName(exact);
  const within = (it: BoardItem) => {
    const b = was.get(it.u ?? ""), t = now.get(it.u ?? "");
    if (!t || b) return !!t && keyOf(mergeItem(b!, it, t)) === keyOf(t);
    return !met.has(it.u!) && !!met.set(it.u!, it); // which of several saves of a new one came can't be told: the first, so what I did since counts as mine
  };
  const not = new Set(added.filter((it) => !exact.has(it) && !within(it)));
  const names = (l: BoardItem[]) => new Set(l.map((it) => it.u)), changed = names(added), arrived = names(added.filter((it) => !not.has(it)));
  const still = gone.filter((it) => (it.u ? (changed.has(it.u) ? !arrived.has(it.u) : now.has(it.u)) : !take(went, keyOf(it))));
  if (added.length === not.size && gone.length === still.length) return base; // it never arrived
  return [...tried.filter((it) => !not.has(it)), ...still];
}

/** What a board's saves no answer came to yet added and took away, and the pages they went with. Kept on the device with the board. */
export interface Sent { added: BoardItem[]; gone: BoardItem[]; pages: BoardPage[][] }
type AsAgreed = { items: BoardItem[]; pages: BoardPage[] };

/** A board's saves no answer came to yet, for `landed`. They were all made from the same board, so no more than one landed. */
export class Unheard {
  private all: Sent;
  private last: (AsAgreed & { was: AsAgreed }) | null = null;
  constructor(kept?: Sent) { this.all = kept ?? { added: [], gone: [], pages: [] }; }
  add(was: AsAgreed, items: BoardItem[], pages: BoardPage[]) { this.sent(); this.last = { was, items, pages }; }
  clear() { this.last = null; this.all = { added: [], gone: [], pages: [] }; }
  /** All of them together. The last is told apart only here: most saves are heard, and a full board takes a while to compare. */
  sent(): Sent {
    const { last, all } = this;
    if (last) {
      this.last = null;
      this.all = {
        added: [...all.added, ...without(without(last.items, last.was.items), all.added)],
        gone: [...all.gone, ...without(without(last.was.items, last.items), all.gone)],
        pages: all.pages.some((p) => same(p, last.pages)) ? all.pages : [...all.pages, last.pages],
      };
    }
    return this.all;
  }
  /** `was` (the board as last agreed) as `theirs` shows it became by one of them. */
  since(was: AsAgreed, theirs: BoardItem[], pages: BoardPage[]): AsAgreed {
    const s = this.sent();
    if (!s.pages.length) return was;
    return { items: landed(was.items, [...without(was.items, s.gone), ...s.added], theirs), pages: s.pages.find((p) => same(p, pages)) ?? was.pages };
  }
}

/** What the app itself sizes, moves or fills after the step that put it there: automation frames (flow/canvas.tsx), a
 * notebook's card (grown to record in, and what it carries of the write-up), frames
 * that fill themselves (grid.rs), and the lines tied to an automation. The name says which one it is, whatever its size now. */
function selfName(l: BoardItem[]) {
  const autos = new Set(l.flatMap((it) => (it.t === "auto" && it.id ? [it.id] : []))), on = (id?: string) => !!id && autos.has(id);
  const none = { x1: 0, y1: 0, x2: 0, y2: 0, pts: 0, af: 0, bf: 0, pg: 0 };
  return (it: BoardItem): string | null =>
    it.t === "auto" ? `auto ${it.trigger}` : it.t === "notebook" ? `notebook ${it.notebook}` : it.t === "frame" && it.fill ? `frame ${it.id}`
    : it.t === "shape" && (on(it.a) || on(it.b)) ? (it.id ? `line ${it.id}` : keyOf({ ...it, ...none }))
    : it.t === "dim" && (on(it.ar?.[0]) || on(it.br?.[0])) ? keyOf({ ...it, ...none }) : null;
}
/** Each of those in `a` with the one it is in `b`: the very same, else the one in the same place, else the next of its name. */
function twins(a: BoardItem[], b: BoardItem[]): Map<BoardItem, BoardItem> {
  const nameA = selfName(a), nameB = selfName(b), left = new Map<string, BoardItem[]>(), out = new Map<BoardItem, BoardItem>();
  for (const it of b) { const k = nameB(it); if (k) left.set(k, [...(left.get(k) ?? []), it]); }
  const mine = a.flatMap((it) => { const k = nameA(it); return k ? [[it, left.get(k) ?? []] as const] : []; });
  const place = (it: BoardItem) => ("x" in it ? `${it.x} ${it.y}` : "");
  for (const fits of [(p: BoardItem, q: BoardItem) => p === q, (p: BoardItem, q: BoardItem) => place(p) === place(q), () => true])
    for (const [it, l] of mine) if (!out.has(it)) { const i = l.findIndex((q) => fits(it, q)); if (i >= 0) out.set(it, l.splice(i, 1)[0]!); }
  return out;
}

/** `mine` and `theirs` to merge (`mergeKnown`), where a frame that both changed since `base` is one with both changes: two windows
 * that each fitted it to its steps would have left two. */
export function oneOfEach(base: BoardItem[], mine: BoardItem[], theirs: BoardItem[]): [BoardItem[], BoardItem[]] {
  const had = twins(mine, base), here = twins(base, theirs), both = new Map<BoardItem, BoardItem>();
  const out = mine.map((it) => {
    const b = had.get(it), t = b && here.get(b);
    if (!t || it === b || t === b) return it;
    both.set(t, mergeItem(b, it, t));
    return both.get(t)!;
  });
  return both.size ? [out, theirs.map((it) => both.get(it) ?? it)] : [mine, theirs];
}

/** A card still where its frame's rule put it, not moved or sized by hand (grid.rs `untouched`). */
const asPlaced = (c: BoardChat, f: BoardFrame) => !!c.rp && [c.x - f.x, c.y - f.y, c.w, c.h].every((v, i) => Math.abs(v - c.rp![i]!) < 0.5);

/**
 * A step of undo or redo from `was` to `to`, on a board that is not shared and is `now` something else: only what that step
 * changed (`mergePlain`). What the app sized or filled since is no step, so it is taken as it is now on both sides, or the
 * one from before would come back beside it. Also gives the two sides as they were taken, for the way back.
 */
export function mergeStep(was: BoardItem[], to: BoardItem[], now: BoardItem[]): { now: BoardItem[]; was: BoardItem[]; to: BoardItem[] } {
  if (now === was) return { now: to, was, to };
  // Page 2 and later: what was drawn here has no `pg`, what was read back from the app has. All one page: say so on all, or nothing matches.
  const pg = [now, to, was].flat().find((it) => it.pg)?.pg;
  if (pg) [now, to, was] = [now, to, was].map((l) => l.map((it) => onPage(it, pg))) as [BoardItem[], BoardItem[], BoardItem[]];
  const here = twins(was, now);
  if (here.size) {
    const before = twins(to, was), frames = new Map<string, [BoardFrame, BoardFrame | null]>(); // by id: a frame that fills itself, now and after the step
    for (const it of here.values()) if (it.t === "frame") frames.set(it.id!, [it, null]);
    to = to.map((it) => {
      const w = before.get(it), n = w && here.get(w);
      if (!n) return it;
      const next = w === it ? n : mergeItem(w, it, n);
      if (next.t === "frame") frames.get(next.id!)![1] = next;
      return next;
    });
    was = was.map((it) => here.get(it) ?? it);
    // The cards such a frame was given since go with it.
    const had = new Set(frames.size ? was.map(keyOf) : []);
    let given = now.filter((it) => it.t === "chat" && !!it.rf && frames.has(it.rf) && !had.has(keyOf(it))) as BoardChat[];
    // One the frame placed anew, of a chat the step brings back: the step's card is the one, or the chat would be there twice.
    const back = new Set(given.length ? to.flatMap((it) => (it.t === "chat" && it.rf ? [`${it.rf} ${it.chat}`] : [])) : []);
    const again = new Set<BoardItem>(given.filter((c) => back.has(`${c.rf} ${c.chat}`) && asPlaced(c, frames.get(c.rf!)![0])));
    now = now.filter((it) => !again.has(it));
    given = given.filter((c) => !again.has(c));
    was = [...was, ...given];
    to = relink([...to, ...given.flatMap((c) => { const [n, t] = frames.get(c.rf!)!; return t ? [{ ...c, x: c.x + t.x - n.x, y: c.y + t.y - n.y }] : []; })]);
  }
  return { now: mergePlain(was, to, now), was, to };
}

/** The common ids' slots filled in `order`'s sequence: a change of order I made carries over; other items keep their places. */
function reorder<T>(out: T[], key: (t: T) => string | undefined, order: string[]): T[] {
  const want = order.filter((k) => out.some((t) => key(t) === k));
  const at = out.flatMap((t, i) => (key(t) !== undefined && want.includes(key(t)!) ? [i] : []));
  const byKey = new Map(out.map((t) => [key(t), t]));
  const res = out.slice();
  at.forEach((i, n) => { res[i] = byKey.get(want[n])!; });
  return res;
}
const keysOf = <T,>(l: T[], key: (t: T) => string | undefined) => l.map(key).filter((k): k is string => !!k);

/** Pages by id: both sides' new pages stay, a page either side removed goes, a rename of mine is mine, and a reorder of mine (if I made one) sets the order. */
export function mergePages(base: BoardPage[], mine: BoardPage[], theirs: BoardPage[]): BoardPage[] {
  if (same(mine, base)) return theirs;
  if (same(theirs, base)) return mine;
  const B = new Map(base.map((p) => [p.id, p])), M = new Map(mine.map((p) => [p.id, p])), T = new Set(theirs.map((p) => p.id));
  const added = new Map<string, BoardPage[]>(); // my new pages, under the id of the page before each in mine
  let prev = "";
  for (const p of mine) { if (!B.has(p.id) && !T.has(p.id)) added.set(prev, [...(added.get(prev) ?? []), p]); else prev = p.id; }
  const out: BoardPage[] = [...(added.get("") ?? [])];
  let pending: BoardPage[] = []; // mine go after what they added at the same spot
  for (const t of theirs) {
    const b = B.get(t.id), m = M.get(t.id);
    if (b) { out.push(...pending); pending = []; }
    if (!(b && !m)) out.push(b && m && !same(m, b) ? { ...t, ...m } : t); // else I removed it
    pending.push(...(added.get(t.id) ?? []));
  }
  out.push(...pending);
  for (const [k, l] of added) if (k && !theirs.some((p) => p.id === k)) out.push(...l); // anchor gone from theirs
  const common = (l: BoardPage[]) => keysOf(l, (p) => p.id).filter((id) => B.has(id) && M.has(id) && T.has(id));
  return same(common(mine), common(base)) ? out : reorder(out, (p) => p.id, common(mine));
}

/** The server refused a save made from a stale read. */
export const isStale = (e: unknown) => /stale:/i.test(e instanceof Error ? e.message : String(e));

/** The joined board's host could not be reached (the backend's words, `remote/joined.rs`). */
export const isUnreachable = (e: unknown) => /Couldn't reach the host/.test(e instanceof Error ? e.message : String(e));

function personHue(id: string): number {
  let h = 0;
  for (const c of id) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return (h % 10) * 30 + 45;
}

/** A colour per person, the same on every screen. Never red: it reads as something gone wrong. */
export function personColour(id: string): string {
  return id === "host" ? "#2f6fde" : `hsl(${personHue(id)}, 75%, 45%)`;
}

/** For a name on that colour: white is lost on the light ones (yellow, green, turquoise). */
export const personInk = (id: string) => (id === "host" || personHue(id) >= 225 ? "#ffffff" : "#111111");

export interface LiveIo {
  get(): Promise<{ items: BoardItem[]; pages: BoardPage[]; rev: number }>;
  put(items: BoardItem[], pages: BoardPage[], baseRev: number): Promise<number>;
  /** What the editor holds now. */
  local(): { items: BoardItem[]; pages: BoardPage[] };
  /** Show a merged board (keep the view, the page in front and the selection by `u`). */
  apply(items: BoardItem[], pages: BoardPage[]): void;
  /** False mid-gesture or mid-typing: a merge waits until the hand is lifted. */
  idle(): boolean;
  error?(e: unknown): void;
  /** The host can't be reached (on) with these edits waiting, as made from `base` at `rev`; or it is back and they went (off). */
  offline?(on: boolean, kept?: { items: BoardItem[]; pages: BoardPage[]; base: BoardItem[]; basePages: BoardPage[]; rev: number; unheard: Sent }): void;
}

/**
 * Keeps one editor in step with the server: `save` sends its changes (merging and retrying when someone saved
 * first), `pull` takes others' changes in (merged with any of its own not yet saved). One at a time.
 */
export class LiveSync {
  base: BoardItem[] = [];
  basePages: BoardPage[] = [];
  rev = 0;
  /** A save or a read is under way. */
  busy = false;
  private wantSave = false;
  private wantPull = false;
  private io: LiveIo;
  unheard = new Unheard();
  offline = false;
  /** How long to wait before trying the host again while it is unreachable. */
  retryMs = 5000;
  private retry = 0;
  constructor(io: LiveIo) { this.io = io; }

  /** A fresh read of the whole board. */
  reset(items: BoardItem[], pages: BoardPage[], rev: number) {
    if (rev !== this.rev) this.unheard.clear(); // else one of them may land yet
    this.base = items;
    this.basePages = pages;
    this.rev = rev;
  }

  /** What a read of the board is merged from. */
  since(theirs: BoardItem[], pages: BoardPage[]) { return this.unheard.since({ items: this.base, pages: this.basePages }, theirs, pages); }

  save() {
    this.wantSave = true;
    if (this.offline) this.keep(); // a restart now must not lose this edit
    void this.run();
  }
  pull() { this.wantPull = true; void this.run(); }

  private async run() {
    if (this.busy) return;
    if (!this.io.idle()) { window.setTimeout(() => void this.run(), 200); return; }
    this.busy = true;
    try {
      while (this.wantPull || this.wantSave) {
        if (this.wantPull) { this.wantPull = false; await this.merge(); }
        if (this.wantSave) {
          await this.handsOff();
          this.wantSave = false;
          const { items, pages } = this.io.local();
          const ids = withIds(items);
          if (ids !== items) this.io.apply(ids, pages);
          if (!this.unheard.sent().pages.length && sameList(ids, this.base) && same(pages, this.basePages)) { this.back(); continue; }
          try {
            this.unheard.add({ items: this.base, pages: this.basePages }, ids, pages);
            this.rev = await this.io.put(ids, pages, this.rev);
            this.unheard.clear();
            this.base = ids;
            this.basePages = pages;
            this.back();
          } catch (e) {
            if (isUnreachable(e) && this.io.offline) { this.wait(); break; }
            if (!isStale(e)) throw e;
            this.wantPull = this.wantSave = true; // someone saved first: merge onto theirs, then save
          }
        }
      }
    } catch (e) {
      this.io.error?.(e);
    } finally {
      this.busy = false;
    }
  }

  /** A drag or a line begun while the host was being asked ends first: it would put back the board as it was when it began, without what others drew. */
  private async handsOff() { while (!this.io.idle()) await new Promise((ok) => setTimeout(ok, 50)); }

  /** Edits wait for the host: kept (the window stores them), and tried again until it answers. */
  private wait() {
    this.offline = true;
    this.keep();
    if (!this.retry) this.retry = window.setTimeout(() => { this.retry = 0; this.wantPull = this.wantSave = true; void this.run(); }, this.retryMs);
  }

  /** What the editor holds now (edits made since the failed save too), with the host's board it was made from. */
  private keep() {
    const { items, pages } = this.io.local();
    this.io.offline?.(true, { items: withIds(items), pages, base: this.base, basePages: this.basePages, rev: this.rev, unheard: this.unheard.sent() });
  }

  /** The host answered, or nothing is waiting any more. */
  private back() {
    if (!this.offline) return;
    this.offline = false;
    this.io.offline?.(false);
  }

  private async merge() {
    const t = await this.io.get();
    if (t.rev < this.rev) return;
    await this.handsOff();
    const { items, pages } = this.io.local();
    const was = this.since(t.items, t.pages);
    const merged = merge3(was.items, withIds(items), t.items);
    const mergedPages = mergePages(was.pages, pages, t.pages);
    this.reset(t.items, t.pages, t.rev);
    this.io.apply(merged, mergedPages);
    if (!sameList(merged, t.items) || !same(mergedPages, t.pages)) this.wantSave = true;
    else this.back(); // the host already has everything of mine (a save that timed out landed late)
  }
}
