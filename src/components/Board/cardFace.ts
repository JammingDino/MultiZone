// The Grid's cards as page elements: what a chat card and a widget look like, given their words. chatCards.ts puts them on a
// board and keeps them up to date; the design page (src/prototypes/grid-cards) shows the same ones with made-up words. Their
// colours come from the state they say (`data-tone`, lib/gridTheme.ts toneCss), their layout from styles.css.
import { chipWord, whenWord, type CardState } from "@/lib/gridCards";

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
export interface WidgetFace { el: HTMLDivElement; title: HTMLSpanElement; count: HTMLSpanElement; list: HTMLDivElement }
export function makeWidgetFace(): WidgetFace {
  const e = el("div", "mz-gc mz-wg"), head = el("div", "mz-gc-head"), icon = el("span", "mz-wg-icon"), title = el("span", "mz-gc-title"), count = el("span", "mz-wg-count"), list = el("div", "mz-wg-list");
  icon.setAttribute("aria-hidden", "true");
  head.append(icon, title, count);
  e.append(head, list);
  return { el: e, title, count, list };
}
export interface WidgetWords {
  kind: string; title: string; count: string; tone: CardState;
  rows: { title: string; word: string; state: CardState; open?: () => void }[]; more: number;
  /** A figure and lines under it; a tab puts what follows on the right. */
  lines: string[];
  /** The last days' figures, today last, drawn as a small line beside the figure. */
  days?: number[];
  /** A goal's items: how many are in, how many are being worked on, of how many. */
  steps?: { done: number; working: number; of: number };
  empty: string;
}
/** Puts in what a widget shows; `lv` 0 is only its name. */
export function drawWidgetFace(f: WidgetFace, lv: number, w: WidgetWords, foot?: HTMLElement) {
  if (f.el.dataset.kind !== w.kind) { f.el.dataset.kind = w.kind; f.el.querySelector(".mz-wg-icon")!.innerHTML = mark(WIDGET_ICON[w.kind] ?? WIDGET_ICON.chats!); }
  f.el.dataset.tone = w.tone;
  put(f.title, w.title); put(f.count, w.count);
  f.el.setAttribute("aria-label", `${w.title}${w.count ? `: ${w.count}` : ""}`);
  const out: HTMLElement[] = [];
  if (lv > 0) {
    for (const r of w.rows) {
      const b = el("button", "mz-wg-row"), dot = el("span", "mz-gc-dot"), word = el("span", "mz-wg-word", r.word); b.type = "button";
      dot.dataset.tone = word.dataset.tone = r.state;
      b.append(dot, el("span", "mz-wg-name", r.title), word);
      b.dataset.state = r.state; b.title = `Open "${r.title}"`;
      b.addEventListener("click", (ev) => { ev.stopPropagation(); r.open?.(); });
      out.push(b);
    }
    if (w.more > 0) out.push(el("div", "mz-wg-more", `${w.more} more`));
    if (w.steps && w.steps.of > 0) {
      const { done, working, of } = w.steps, t = el("div", "mz-wg-steps");
      // A piece for each item, the ones being worked on breathing; past 24 it is one bar.
      if (of <= 24) for (let i = 0; i < of; i++) { const s = el("i", ""); s.dataset.s = i < done ? "done" : i < done + working ? "working" : ""; t.append(s); }
      else for (const [n, s] of [[done, "done"], [working, "working"], [of - done - working, ""]] as const) if (n > 0) { const p = el("i", ""); p.dataset.s = s; p.style.flexGrow = String(n); t.append(p); }
      t.setAttribute("role", "progressbar"); t.setAttribute("aria-valuenow", String(Math.round((100 * done) / of)));
      out.push(t);
    }
    w.lines.forEach((l, i) => {
      const [a, b] = l.split("\t"), big = i === 0 && w.kind === "spend", d = el("div", big ? "mz-wg-big" : "mz-wg-line", a);
      if (b) d.append(el("span", "mz-wg-num", b));
      if (big && w.days?.some((v) => v > 0)) d.insertAdjacentHTML("beforeend", dayLine(w.days));
      out.push(d);
    });
    if (foot) out.push(foot);
    if (!w.rows.length && w.empty) out.push(el("div", "mz-wg-empty", w.empty));
  }
  f.list.replaceChildren(...out);
}
function dayLine(days: number[]): string {
  const max = Math.max(...days), W = 84, H = 28;
  const pts = days.map((v, i) => `${((i * (W - 4)) / (days.length - 1) + 2).toFixed(1)},${(H - 3 - (v / max) * (H - 6)).toFixed(1)}`).join(" ");
  return `<svg class="mz-wg-days" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" aria-hidden="true"><polyline points="${pts}"/></svg>`;
}
