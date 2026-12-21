// The Grid's cards as page elements: what a chat card and a widget look like, given their words. chatCards.ts puts them on a
// board and keeps them up to date; the design page (src/prototypes/grid-cards) shows the same ones with made-up words. Their
// colours come from the state they say (`data-tone`, lib/gridTheme.ts toneCss), their layout from styles.css.
import { chipWord, whenWord, type CardState } from "@/lib/gridCards";
import type { GridLook } from "@/lib/gridTheme";

export const el = <K extends keyof HTMLElementTagNameMap>(tag: K, cls: string, text?: string) => { const e = document.createElement(tag); e.className = cls; if (text !== undefined) e.textContent = text; return e; };
/** A mark in a 16 px box, drawn in the text's colour. */
export const mark = (paths: string, px = 14) => `<svg viewBox="0 0 16 16" width="${px}" height="${px}" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${paths}</svg>`;
const put = (e: HTMLElement, text: string) => { if (e.textContent !== text) e.textContent = text; };

// A state's mark on its chip, beside the word; working has three dots that breathe instead.
const CHIP_ICON: Partial<Record<CardState, string>> = {
  needs: '<path d="M8 2.2v6.6M8 12.6v.2"/>', done: '<path d="M3 8.5l3.4 3.4L13 5"/>', finished: '<path d="M3 8.5l3.4 3.4L13 5"/>',
  failed: '<path d="M8 2.6 14 13H2zM8 6.6v3M8 11.3v.1"/>', locked: '<path d="M3.5 7.5h9v6h-9zM5.5 7.5V5a2.5 2.5 0 0 1 5 0v2.5"/>',
};
/** Puts state `state` and its word on chip `e`. */
export function drawChip(e: HTMLElement, state: CardState, word: string) {
  const sig = `${state}|${word}`;
  if (e.dataset.sig === sig) return;
  e.dataset.sig = sig;
  const i = el("span", state === "working" ? "mz-gc-dots" : "mz-gc-chip-i");
  i.setAttribute("aria-hidden", "true");
  if (state === "working") i.append(el("i", ""), el("i", ""), el("i", "")); else if (CHIP_ICON[state]) i.innerHTML = mark(CHIP_ICON[state]!, 11); else i.append(el("i", "mz-gc-chip-dot"));
  e.replaceChildren(i, el("span", "mz-gc-chip-w", word));
}

/** A chat card's parts: its name, state and time, what it is doing, a goal's figures, the chat's end, and what it asks. */
export interface Face { el: HTMLDivElement; head: HTMLDivElement; dot: HTMLSpanElement; title: HTMLSpanElement; chip: HTMLSpanElement; row: HTMLDivElement; when: HTMLSpanElement; line: HTMLDivElement; meta: HTMLDivElement; body: HTMLDivElement; ask: HTMLDivElement; run: HTMLDivElement }
export function makeFace(): Face {
  const e = el("div", "mz-gc mz-gc-chat"), head = el("div", "mz-gc-head"), dot = el("span", "mz-gc-dot"), title = el("span", "mz-gc-title"), chip = el("span", "mz-gc-chip"), row = el("div", "mz-gc-say"), when = el("span", "mz-gc-when");
  const line = el("div", "mz-gc-line"), meta = el("div", "mz-gc-meta"), body = el("div", "mz-gc-body"), ask = el("div", "mz-gc-ask"), run = el("div", "mz-gc-run");
  run.setAttribute("aria-hidden", "true"); dot.setAttribute("aria-hidden", "true");
  head.append(dot, title); row.append(chip, when);
  e.append(head, row, line, meta, body, ask, run);
  return { el: e, head, dot, title, chip, row, when, line, meta, body, ask, run };
}
export interface FaceWords { title: string; state: CardState; word: string; zone?: string | null; at?: number; line?: string; meta?: string }
/** Puts a card's words in at level `lv` (gridCards.ts levelOf); its body and what it asks are the caller's. */
export function drawFace(f: Face, lv: number, w: FaceWords) {
  put(f.title, w.title);
  f.dot.style.background = w.zone ?? "";
  drawChip(f.chip, w.state, lv === 0 && w.state === "done" ? "Done" : chipWord(w.state, w.word));
  if (lv === 2) { if (f.chip.parentElement !== f.head) f.title.after(f.chip); } else if (f.chip.parentElement !== f.row) f.row.prepend(f.chip); // close up it is the chat's own header strip: name and state in a line
  put(f.when, w.at ? whenWord(w.at) : "");
  put(f.line, w.line ?? "");
  put(f.meta, w.meta ?? "");
}

/** Each widget's mark in its head: a list, a bell, a coin, a flag. */
const WIDGET_ICON: Record<string, string> = {
  chats: '<path d="M5.5 4h8M5.5 8h8M5.5 12h8"/><path d="M2.5 4h.01M2.5 8h.01M2.5 12h.01"/>',
  needs: '<path d="M4 11.5V7a4 4 0 0 1 8 0v4.5l1 1H3z"/><path d="M6.8 14.2a1.4 1.4 0 0 0 2.4 0"/>',
  spend: '<circle cx="8" cy="8" r="5.8"/><path d="M9.8 6.2c-.3-.6-1-1-1.8-1-1 0-1.8.6-1.8 1.4 0 1.9 3.7 1 3.7 2.9 0 .8-.8 1.4-1.9 1.4-.8 0-1.6-.4-1.9-1M8 4v1.2M8 10.9V12"/>',
  "goals-week": '<path d="M3 13V8M8 13V3M13 13V6"/>',
  goal: '<path d="M3.5 14V2.5M3.5 3h8l-1.6 2.6L11.5 8.2h-8"/>',
};
export interface WidgetFace { el: HTMLDivElement; head: HTMLDivElement; title: HTMLSpanElement; count: HTMLSpanElement; list: HTMLDivElement }
export function makeWidgetFace(): WidgetFace {
  const e = el("div", "mz-gc mz-wg"), head = el("div", "mz-gc-head"), icon = el("span", "mz-wg-icon"), title = el("span", "mz-gc-title"), count = el("span", "mz-wg-count"), list = el("div", "mz-wg-list");
  icon.setAttribute("aria-hidden", "true");
  head.append(icon, title, count);
  e.append(head, list);
  return { el: e, head, title, count, list };
}
/** Something a widget's button does; `text` is its words, or its name when it is only a mark. */
export interface Act { text: string; run: () => void }
/** What waits for you, answered on the widget: `yes` and `no` answer it, `open` shows it where it is. */
export interface Ask { what: string; from: string; when: string; yes?: Act; no?: Act; open: Act }
export interface WidgetWords {
  kind: string; title: string; tone: CardState;
  /** How many, beside its name. */
  count: string;
  chip?: { state: CardState; word: string };
  rows: { title: string; word: string; state: CardState; when: string; open?: () => void }[]; more: number;
  asks?: Ask[];
  /** The one thing it is about ("$2.18"), what that is of ("of 6 done") and the line under it. */
  big?: string; of?: string; sub?: string;
  /** The last days' figures, oldest first, today last. */
  days?: { name: string; v: number; money: string }[];
  /** How many of each: finished, still open, failed, ready for you. */
  facts?: { name: string; n: number; s: string }[];
  /** A goal's items: how many are in, how many are being worked on, of how many; and each with its state. */
  steps?: { done: number; working: number; of: number }; items?: { n: number; title: string; word: string; state: CardState }[];
  /** Smaller lines under the rest; a tab puts what follows on the right. */
  lines: string[];
  /** Where its own page is: a mark in its head. */
  open?: Act;
  empty: string;
}

const OPEN_MARK = mark('<path d="M6 3h7v7M13 3 4 12"/>');
const button = (cls: string, a: Act, svg?: string) => {
  const b = el("button", cls, svg ? undefined : a.text); b.type = "button";
  if (svg) { b.innerHTML = svg; b.title = a.text; b.setAttribute("aria-label", a.text); }
  b.addEventListener("click", (ev) => { ev.stopPropagation(); a.run(); });
  return b;
};
/** A goal's items as a bar: a piece for each, past 24 one for each state. */
function stepBar({ done, working, of }: { done: number; working: number; of: number }): HTMLElement {
  const t = el("div", "mz-wg-steps"), put = (s: string, n = 1) => { const p = el("i", ""); p.dataset.s = s; if (n > 1) p.style.flexGrow = String(n); t.append(p); };
  if (of <= 24) for (let i = 0; i < of; i++) put(i < done ? "done" : i < done + working ? "working" : "");
  else for (const [n, s] of [[done, "done"], [working, "working"], [of - done - working, ""]] as const) if (n > 0) put(s, n);
  t.setAttribute("role", "progressbar"); t.setAttribute("aria-valuenow", String(Math.round((100 * done) / of))); t.setAttribute("aria-label", `${done} of ${of} done${working ? `, ${working} being worked on` : ""}`);
  return t;
}
/** The last days: bars with a letter each, a filled line, or a table (Ledger, today first). */
function dayChart(look: GridLook, days: NonNullable<WidgetWords["days"]>): HTMLElement {
  const top = Math.max(...days.map((d) => d.v)), pct = (v: number) => `${((v / top) * 100).toFixed(1)}%`;
  if (look === "ledger") {
    const t = el("div", "mz-wg-table");
    [...days].reverse().forEach((d, i) => { const r = el("div", ""), bar = el("i", ""), at = el("span", "mz-wg-bar"); bar.style.width = pct(d.v); at.append(bar); r.append(el("span", "", i === 0 ? "Today" : i === 1 ? "Yesterday" : d.name), at, el("b", "", d.money)); t.append(r); });
    return t;
  }
  const box = el("div", look === "glance" ? "mz-wg-area" : "mz-wg-bars");
  box.setAttribute("role", "img"); box.setAttribute("aria-label", `The last ${days.length} days: ${days.map((d) => `${d.name} ${d.money}`).join(", ")}`);
  if (look === "glance") {
    const pts = days.map((d, i) => `${((i * 300) / (days.length - 1)).toFixed(1)},${(64 - (d.v / top) * 56).toFixed(1)}`).join(" ");
    box.innerHTML = `<svg viewBox="0 0 300 66" preserveAspectRatio="none" aria-hidden="true"><polygon points="0,66 ${pts} 300,66"/><polyline points="${pts}" vector-effect="non-scaling-stroke"/></svg>`;
  } else for (const d of days) { const c = el("span", ""), bar = el("i", ""), at = el("span", "mz-wg-bar"); bar.style.height = pct(d.v); at.append(bar); c.append(at, el("em", "", d.name.slice(0, 1))); box.append(c); }
  return box;
}
function askBlock(a: Ask): HTMLElement {
  const e = el("div", "mz-wg-ask"), t = el("button", "mz-wg-askt"), from = el("span", "mz-wg-from", a.from), btns = el("div", "mz-gc-btns");
  t.type = "button"; t.title = a.open.text; t.append(el("span", "mz-wg-what", a.what), from);
  if (a.when) from.append(el("time", "", a.when));
  t.addEventListener("click", (ev) => { ev.stopPropagation(); a.open.run(); });
  if (a.yes) btns.append(button("mz-gc-btn yes", a.yes)); else btns.append(button("mz-gc-btn yes", a.open));
  if (a.no) btns.append(button("mz-gc-btn", a.no));
  for (const b of btns.querySelectorAll("button")) b.setAttribute("aria-label", `${b.textContent}: ${a.what} (${a.from})`);
  e.append(t, btns);
  return e;
}
/** Puts in what a widget shows in look `look`: each says its own thing first. `lv` 0 is only its name (in Glance, its one big thing too). */
export function drawWidgetFace(f: WidgetFace, lv: number, w: WidgetWords, look: GridLook = "chat") {
  if (f.el.dataset.kind !== w.kind) { f.el.dataset.kind = w.kind; f.el.querySelector(".mz-wg-icon")!.innerHTML = mark(WIDGET_ICON[w.kind] ?? WIDGET_ICON.chats!); }
  f.el.dataset.tone = w.tone;
  put(f.title, w.title); put(f.count, lv === 0 && look === "glance" ? w.count || w.big || "" : w.count);
  const says = w.big ? `${w.big}${w.of ? ` ${w.of}` : ""}` : w.count;
  f.el.setAttribute("aria-label", `${w.title}${says ? `: ${says}` : ""}`);
  f.head.querySelectorAll(":scope > :is(.mz-gc-chip, .mz-gc-open)").forEach((e) => e.remove());
  if (w.chip && lv > 0 && (look === "chat" || w.tone === "needs")) { const c = el("span", "mz-gc-chip"); c.dataset.tone = w.chip.state; drawChip(c, w.chip.state, w.chip.word); f.head.append(c); }
  if (w.open && lv > 0) f.head.append(button("mz-gc-open", w.open, OPEN_MARK));
  const out: HTMLElement[] = [], add = (cls: string, text: string) => { const e = el("div", cls, text); out.push(e); return e; };
  if (lv > 0) {
    for (const r of w.rows) {
      const b = el("button", "mz-wg-row"); b.type = "button";
      b.dataset.state = b.dataset.tone = r.state; b.title = `Open "${r.title}"`;
      b.append(el("span", "mz-gc-dot"), el("span", "mz-wg-name", r.title), el("span", "mz-wg-word", look === "glance" ? r.word : r.word.replace(/^✓ /, "").split(/: | · /)[0]!), el("time", "", r.when));
      b.addEventListener("click", (ev) => { ev.stopPropagation(); r.open?.(); });
      out.push(b);
    }
    for (const a of w.asks ?? []) out.push(askBlock(a));
    if (w.more > 0 && w.asks?.length === 1 && (look === "glance" || look === "colour")) out[0]!.querySelector(".mz-gc-btns")!.append(el("span", "mz-wg-after", `${w.more} more after this`));
    else if (w.more > 0) add("mz-wg-more", w.asks?.length ? `${w.more} more after ${w.asks.length === 1 ? "this" : "these"}` : `${w.more} more`);
    const listed = look === "ledger" && !!w.items?.length;
    if (w.big && !listed) { const e = add("mz-wg-big", w.big); if (w.of) e.append(el("small", "", ` ${w.of}`)); }
    if (w.steps && w.steps.of > 0 && !listed) out.push(stepBar(w.steps));
    if (listed) for (const t of w.items!) { const r = add("mz-wg-item", ""), word = el("em", "", t.word); word.dataset.tone = t.state; r.append(el("span", "", String(t.n)), el("b", "", t.title), word); }
    if (w.facts) {
      const all = w.facts.reduce((n, x) => n + (x.s === "needs" ? 0 : x.n), 0);
      if (all && (look === "chat" || look === "colour")) { const bar = el("div", "mz-wg-split"); bar.setAttribute("aria-hidden", "true"); for (const x of w.facts) if (x.n && x.s !== "needs") { const i = el("i", ""); i.dataset.s = x.s; i.style.flexGrow = String(x.n); bar.append(i); } out.push(bar); }
      const list = el("div", "mz-wg-facts");
      for (const x of w.facts) { const r = el("div", ""); r.dataset.s = x.n ? x.s : ""; const b = el("b", "", String(x.n)); if (x.n && x.s === "needs") b.dataset.tone = "needs"; r.append(el("span", "", x.name), b); list.append(r); }
      out.push(list);
    }
    if (w.sub) add("mz-wg-sub", w.sub);
    const days = w.days?.some((d) => d.v > 0) ? dayChart(look, w.days) : null;
    if (days && look !== "glance") out.push(days);
    for (const l of w.lines) { const [a, b] = l.split("\t"), e = add("mz-wg-line", a!); if (b) e.append(el("span", "mz-wg-num", b)); }
    if (days && look === "glance") out.push(days); // along the card's foot
    if (!w.rows.length && !w.asks?.length && w.empty) { const e = add("mz-wg-empty", w.empty); if (w.kind === "needs" && w.tone !== "needs") e.insertAdjacentHTML("afterbegin", mark('<path d="M3 8.5l3.4 3.4L13 5"/>', 18)); }
  }
  f.list.replaceChildren(...out);
}
