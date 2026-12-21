// The chats a guest may open on a shared board, drawn over their boxes like the real chat: the owner's card
// (components/Board/cardFace.ts) in the host's theme, and close up the shared-chat page's own messages. Loaded only once
// the host says a box is open to this guest, so a guest with no chat gets none of it. Each chat is read with its own token
// on the routes its shared page uses; when the host shuts it, its token, words and name go from here at once.
import { drawFace, el, makeFace, mark, type Face } from "@/components/Board/cardFace";
import type { View } from "@/lib/board";
import { CARD_RADIUS, charsFor, levelOf, stateOf, tailOf } from "@/lib/gridCards";
import { paletteOf, wearTheme } from "@/lib/gridTheme";
import { emptyAsk, onStream, type HostAsk } from "@/lib/hostAsk";
import { paintTheme } from "@/lib/themeDom";
import type { BoardChat, BoardItem } from "@/lib/types";
import type { ThemePrefs } from "@/store/app";
import { forgetChat, type JoinedChat } from "./chats";
import { follow } from "./stream";
import { guestTheme, MODE, readTheme, THEME } from "./theme";
import { reread, thread } from "./thread";
import type { Author } from "./units";
import { recall, remember } from "./who";
import "@/styles.css";

/** Streams open at once. A browser allows six connections to one address, and the board's own needs some. The rest of the
 * chats are asked every few seconds instead. */
const LIVE = 3, ASK_MS = 5000;
/** Words as they are written are drawn this often at most. */
const DRAW_MS = 50, SETTLE_MS = 100;

interface Chat { id: string; token: string; ask: HostAsk; title: string; me: Author; known: boolean; stop: AbortController; live: AbortController | null; asks: number }
interface Card extends Face { it: BoardChat; chat: Chat; near: boolean; sw: number; sh: number; thread: ReturnType<typeof import("./cardThread").threadIn> | null; threadEl: HTMLElement | null }

let closeUp: typeof import("./cardThread") | null = null;

function wear(t: ThemePrefs | null) {
  if (t) remember(THEME, JSON.stringify(t));
  const theme = guestTheme(t ?? readTheme(), recall(MODE));
  paintTheme(theme);
  wearTheme(paletteOf(theme));
  document.documentElement.classList.add("mz-worn"); // the page round the cards, too (guest-board.html)
}

export class GuestCards {
  private chats = new Map<string, Chat>();
  private cards = new Map<string, Card>();
  private layer = el("div", "");
  private at: View | null = null; // the view the cards are laid out for
  private settle = 0;
  private drawing = 0;
  private every = window.setInterval(() => this.balance(true), ASK_MS);
  constructor(private api: string, above: HTMLElement, private on: { open: (chat: string) => void; ended: () => void; changed: () => void }) {
    this.layer.id = "cards";
    above.before(this.layer);
    wear(null);
  }

  /** Whether box `u` shows its chat now. */
  has(u: string | undefined): boolean { return !!u && !!this.cards.get(u)?.chat.known; }
  get size() { let n = 0; for (const c of this.cards.values()) if (c.chat.known) n++; return n; }

  /** The boxes on the page, those of them the host says are open (`{u: chat}`), and the view. */
  show(items: BoardItem[], open: Record<string, string>, joined: JoinedChat[], v: View) {
    const want = new Map<string, [BoardChat, JoinedChat]>();
    for (const it of items) {
      const mine = it.t === "chat" && it.u && open[it.u] ? joined.find((j) => j.chat === open[it.u!]) : undefined;
      if (mine) want.set(it.u!, [it as BoardChat, mine]);
    }
    for (const [u, c] of this.cards) { const w = want.get(u); if (!w || w[1].token !== c.chat.token) this.take(u); }
    const using = new Set([...want.values()].map(([, j]) => j.token));
    for (const c of this.chats.values()) if (!using.has(c.token)) this.close(c); // off the board, or on a page not looked at
    let fresh = false;
    for (const [u, [it, j]] of want) {
      let c = this.cards.get(u);
      if (!c) {
        let chat = this.chats.get(j.chat);
        if (!chat) this.chats.set(j.chat, (chat = { id: j.chat, token: j.token, ask: emptyAsk, title: "", me: { id: "", name: "" }, known: false, stop: new AbortController(), live: null, asks: 0 }));
        this.cards.set(u, (c = this.make(it, chat)));
        fresh = true;
      }
      c.it = it;
    }
    const S = this.at;
    window.clearTimeout(this.settle);
    if (!S || S.z === v.z) { this.at = v; this.place(); } // slid only: they keep their size
    else { // while it is zoomed, a picture of them; laid out again once it rests
      const k = v.z / S.z;
      this.layer.style.transform = `translate(${v.x - S.x * k}px,${v.y - S.y * k}px) scale(${k})`;
      this.settle = window.setTimeout(() => { this.at = v; this.place(); }, SETTLE_MS);
    }
    if (fresh) this.balance();
  }

  /** Everything of every chat off the page. */
  drop() {
    window.clearInterval(this.every); window.clearTimeout(this.settle); window.clearTimeout(this.drawing);
    for (const c of [...this.chats.values()]) this.close(c);
    this.layer.remove();
  }

  private make(it: BoardChat, chat: Chat): Card {
    const f = makeFace(), open = el("button", "mz-gc-open");
    open.type = "button"; open.title = "Open this chat"; open.setAttribute("aria-label", "Open this chat");
    open.innerHTML = mark('<path d="M6 3h7v7M13 3 4 12"/>');
    open.addEventListener("click", () => this.on.open(chat.id));
    f.head.append(open);
    f.el.setAttribute("role", "group");
    f.el.style.display = "none"; // its private box shows until its first words are here
    this.layer.append(f.el);
    return { ...f, it, chat, near: false, sw: 0, sh: 0, thread: null, threadEl: null };
  }
  private take(u: string) {
    const c = this.cards.get(u);
    if (!c) return;
    this.cards.delete(u);
    c.thread?.drop();
    c.el.remove();
    c.el.replaceChildren(); c.title.textContent = ""; c.el.removeAttribute("aria-label"); // whatever still holds the element holds no words
  }
  /** Stops following chat `c`, and takes its cards off the page. */
  private close(c: Chat) {
    c.stop.abort(); c.live?.abort();
    this.chats.delete(c.id);
    for (const [u, x] of this.cards) if (x.chat === c) this.take(u);
    c.ask = emptyAsk; c.title = ""; c.known = false;
  }
  /** The host shut it: the share ended, this guest was removed, or the chat is locked or gone. */
  private end(c: Chat) {
    if (c.stop.signal.aborted) return;
    this.close(c);
    forgetChat(c.token);
    this.on.ended();
  }

  /** The largest in sight are followed live; `ask`: the rest are asked how they are. */
  private balance(ask = false) {
    const size = (c: Chat) => { let n = 0; for (const x of this.cards.values()) if (x.chat === c && x.near) n = Math.max(n, x.sw * x.sh); return n; };
    [...this.chats.values()].sort((a, b) => size(b) - size(a)).forEach((c, i) => {
      if (i >= LIVE) {
        if (c.live) { c.live.abort(); c.live = null; void this.read(c, true); }
        else if (ask || !c.known) void this.read(c, !c.known || c.ask.busy || c.asks++ % 6 === 0); // shortcut: a short answer in a fourth chat shows within 30 s; one stream for several chats once people hold that many
        return;
      }
      if (c.live) return;
      const stop = (c.live = new AbortController());
      void follow(`${this.api}/api/guest/events`, c.token, stop.signal, (name, d) => { if (!stop.signal.aborted) this.hear(c, name, d); }, () => this.end(c));
    });
  }

  private hear(c: Chat, name: string, d: any) {
    if (name === "ended") return this.end(c);
    if (name === "ready" || name === "lagged") return void this.read(c, true);
    if (name === "theme") { wear(d); this.on.changed(); return; }
    if (name === "chat-title-updated" && d.title) c.title = d.title;
    else if (name === "stream" && !d.perspectiveZoneId) {
      c.ask = onStream(c.ask, d.event);
      if (["done", "cancelled", "error"].includes(d.event?.type)) void this.read(c);
    } else return;
    this.redraw();
  }

  /** The chat's name and whether it is answering; with `all`, its messages too. */
  private async read(c: Chat, all = false) {
    const get = async (path: string) => {
      try { const r = await fetch(`${this.api}/api/guest${path}`, { headers: { Authorization: `Bearer ${c.token}` }, signal: c.stop.signal }); return { status: r.status, body: await r.json() }; }
      catch { return { status: 0, body: null }; } // out of reach: tried again
    };
    const [me, msgs] = await Promise.all([get("/me"), all ? get("/messages") : null]);
    if (c.stop.signal.aborted) return;
    if ([me.status, msgs?.status].some((s) => s === 401 || s === 423)) return this.end(c);
    if (me.status !== 200 || (all && msgs!.status !== 200)) return;
    const first = !c.known, was = recall(THEME);
    c.known = true;
    c.title = me.body.chat.title; c.me = me.body.me;
    c.ask = reread(c.ask, me.body, msgs?.body);
    if (me.body.theme && JSON.stringify(me.body.theme) !== was) wear(me.body.theme);
    if (first) { this.place(); this.on.changed(); }
    this.redraw();
  }

  private redraw() { if (!this.drawing) this.drawing = window.setTimeout(() => { this.drawing = 0; for (const c of this.cards.values()) this.draw(c); }, DRAW_MS); }

  private place() {
    const S = this.at!, W = this.layer.clientWidth, H = this.layer.clientHeight;
    this.layer.style.transform = "";
    let z = 0;
    for (const c of this.cards.values()) {
      const s = c.el.style, sx = S.x + c.it.x * S.z, sy = S.y + c.it.y * S.z, sw = c.it.w * S.z, sh = c.it.h * S.z;
      c.near = sx < W * 1.5 && sy < H * 1.5 && sx + sw > -W / 2 && sy + sh > -H / 2;
      const show = c.near && c.chat.known, was = s.display !== "none";
      s.display = show ? "" : "none";
      s.zIndex = String(++z);
      const grown = Math.abs(sw - c.sw) > 8 || Math.abs(sh - c.sh) > 8;
      if (grown) { c.sw = sw; c.sh = sh; }
      s.transform = `translate(${Math.round(sx)}px,${Math.round(sy)}px)`;
      if (!show) continue;
      s.width = `${Math.round(sw)}px`; s.height = `${Math.round(sh)}px`;
      s.borderRadius = `${Math.min(CARD_RADIUS * S.z, sw / 4, sh / 4).toFixed(1)}px`;
      c.el.dataset.room = sw < 56 || sh < 34 ? "0" : sh < 62 ? "1" : "2";
      c.el.dataset.slim = sw < 165 ? "1" : "";
      if (grown || !was) this.draw(c);
    }
  }

  private draw(c: Card) {
    const { ask, title, me, known } = c.chat;
    if (!known || !c.near) return;
    const units = thread(ask.msgs, ask.busy), last = units[units.length - 1], block = last?.kind === "agent" ? last.blocks[last.blocks.length - 1] : undefined;
    const step = last?.kind === "agent" && last.running && block?.kind === "steps" ? block.names[block.names.length - 1] : null;
    const { state, word } = stateOf(c.chat.id, { exists: true, locked: false, streaming: ask.busy ? { runningTool: step, content: last?.kind === "agent" && !last.thinking && block?.kind === "text" ? block.text : "" } : null, approvals: 0, questions: 0, unseen: false });
    const size = levelOf(c.sw, c.sh), deep = size === 2 && !!closeUp, lv = size === 2 && !deep ? 1 : size;
    if (size === 2 && !closeUp) void import("./cardThread").then((m) => { closeUp = m; this.redraw(); }, () => {});
    c.el.dataset.lv = String(lv); c.el.dataset.deep = deep ? "1" : "";
    c.el.dataset.state = c.el.dataset.tone = state;
    const name = title || "Shared chat";
    drawFace(c, lv, { title: name, state, word, at: ask.msgs[ask.msgs.length - 1]?.at, line: lv === 1 && ask.busy ? word : "" });
    c.el.setAttribute("aria-label", `${name}: ${word}`);
    c.body.replaceChildren(...(lv === 1 ? tailOf(ask.msgs, charsFor(c.sw, c.sh - (ask.busy ? 40 : 24))).map((b) => el("div", `mz-gc-${b.k}`, b.s)) : []));
    if (deep) {
      if (!c.thread) { c.threadEl = el("div", "mz-gc-thread"); c.threadEl.inert = true; c.ask.before(c.threadEl); c.thread = closeUp!.threadIn(c.threadEl); }
      c.thread.draw(units, me, c.sh);
    } else if (c.thread) { c.thread.drop(); c.threadEl!.remove(); c.thread = c.threadEl = null; }
  }
}
