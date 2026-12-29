// Chats on a shared board, in the guest's browser (src/guest/chats.ts, stream.ts, cards.ts): which chat tokens are kept and
// when they are forgotten, and that a chat the host shuts leaves nothing behind, even while its answer is being written.
import test, { after } from "node:test";
import assert from "node:assert/strict";
import { createServer as http } from "node:http";
import { createServer } from "vite";
import { beOn, chatHere, chatWithCode, codeIn, CHATS, forgetChat, joinedChats, keepChat, linkCode, parseChats, TOKEN } from "../src/guest/chats.ts";
import { events, follow } from "../src/guest/stream.ts";

const T = (c) => c.repeat(64);
const box = new Map();
const storage = { getItem: (k) => box.get(k) ?? null, setItem: (k, v) => void box.set(k, String(v)), removeItem: (k) => void box.delete(k) };
globalThis.localStorage = storage;
// A dropped stream waits 3 s to try again; one still waiting when the tests are done would hold the file open.
const later = globalThis.setTimeout;
globalThis.setTimeout = (f, ms) => { const t = later(f, ms); if (ms === 3000) t.unref(); return t; };

test("a chat joined again keeps only its new token, newest first", () => {
  keepChat({ chat: "a", token: T("1"), code: "AAAA-BBBB-CCCC" });
  keepChat({ chat: "b", token: T("2"), code: "DDDD-EEEE-FFFF" });
  keepChat({ chat: "a", token: T("3"), code: "GGGG-HHHH-JJJJ" });
  assert.deepEqual(joinedChats().map((c) => [c.chat, c.token[0]]), [["a", "3"], ["b", "2"]]);
  assert.equal(chatWithCode("gggghhhhjjjj")?.chat, "a");
  assert.equal(chatWithCode("AAAA-BBBB-CCCC"), null);
});

test("a chat that ended is forgotten here and on its own page, and no other is", () => {
  storage.setItem(TOKEN, T("3"));
  forgetChat(T("3"));
  assert.equal(storage.getItem(TOKEN), null);
  assert.ok(!JSON.stringify([...box]).includes(T("3")));
  assert.deepEqual(joinedChats().map((c) => c.chat), ["b"]);
  storage.setItem(TOKEN, T("9"));
  forgetChat(T("2"));
  assert.equal(storage.getItem(TOKEN), T("9"));
  assert.equal(storage.getItem(CHATS), null, "nothing left: nothing kept");
});

test("two tabs on two chats each come back to their own", () => {
  const tab = () => { const m = new Map(); return { getItem: (k) => m.get(k) ?? null, setItem: (k, v) => void m.set(k, String(v)), removeItem: (k) => void m.delete(k) }; };
  const one = tab(), two = tab(), on = (t) => { globalThis.sessionStorage = t; };
  on(one); beOn(T("1"), "AAAA-BBBB-CCCC");
  on(two); beOn(T("2"), "DDDD-EEEE-FFFF");
  on(one); assert.deepEqual(chatHere(), { token: T("1"), code: "AAAA-BBBB-CCCC" });
  forgetChat(T("1"));
  assert.equal(chatHere().token, "", "a chat that ended is not followed by the other tab's");
  on(tab()); assert.equal(chatHere().token, T("2"), "a new tab: the last chat");
  storage.removeItem(TOKEN);
});

test("what is stored may be nonsense, and nothing in it can break the header", () => {
  for (const raw of [null, "", "{", "7", "{}", '[null,1,{"chat":"a"}]', JSON.stringify([{ chat: "a", code: "", token: "x\r\nX-Evil: 1" + T("1") }]), JSON.stringify([{ chat: "a", code: "", token: `${T("1")},${T("2")}` }])]) assert.deepEqual(parseChats(raw), []);
  assert.equal(parseChats(JSON.stringify(Array.from({ length: 80 }, (_, i) => ({ chat: `c${i}`, code: "", token: T("1") })))).length, 50);
});

test("with storage off, a chat is held for this visit only", () => {
  globalThis.localStorage = { getItem() { throw new Error("blocked"); }, setItem() { throw new Error("blocked"); }, removeItem() { throw new Error("blocked"); } };
  keepChat({ chat: "a", token: T("1"), code: "" });
  assert.equal(joinedChats()[0].chat, "a");
  forgetChat(T("1"));
  assert.deepEqual(joinedChats(), []);
  globalThis.localStorage = storage;
});

test("a pasted link gives its code; a board's link says so; anything else is nothing", () => {
  assert.deepEqual(codeIn(" http://100.1.2.3:8765/guest#ABCD-EFGH-JKMN\n"), { code: "ABCD-EFGH-JKMN", board: false });
  assert.deepEqual(codeIn("https://me.tail.ts.net/guest/board#ABCD-EFGH-JKMN"), { code: "ABCD-EFGH-JKMN", board: true });
  assert.deepEqual(codeIn("abcd-efgh-jkmn"), { code: "abcd-efgh-jkmn", board: false });
  for (const s of ["", "hello", "https://x.example/", "http://h/guest#<script>", "http://h/guest#%E0%A4%A"]) assert.equal(codeIn(s), null, s);
});

test("an event cut anywhere on its way arrives once and whole", () => {
  const text = 'event: ready\ndata: {"people":[]}\n\n: keep-alive\n\nevent: stream\ndata: {"event":{"type":"token","delta":"a\\n\\nb"}}\n\n';
  for (let i = 0; i <= text.length; i++) {
    const got = [], feed = events((n, d) => got.push([n, d]));
    feed(text.slice(0, i)); feed(text.slice(i));
    assert.deepEqual(got, [["ready", { people: [] }], ["stream", { event: { type: "token", delta: "a\n\nb" } }]], `cut at ${i}`);
  }
});

test("a proxy's own line ends, data on several lines and an event that can't be read", (t) => {
  t.mock.method(console, "error", () => {});
  const text = 'event: ready\r\ndata: {"a":\r\ndata: 1}\r\n\r\n:\r\n\r\nevent: theme\r\ndata: <html>\r\n\r\nevent: odd\r\ndata: 1\r\n\r\nevent: ended\r\ndata: {}\r\n\r\n';
  for (let i = 0; i <= text.length; i++) {
    const got = [], feed = events((n, d) => { if (n === "odd") throw new Error("a page that trips over it"); got.push([n, d]); });
    feed(text.slice(0, i)); feed(text.slice(i));
    assert.deepEqual(got, [["ready", { a: 1 }], ["ended", {}]], `cut at ${i}`);
  }
});

// ── A host, and just enough of a page to hang cards on ──

class El {
  constructor(tag) { this.tag = tag; this.kids = []; this.parentElement = null; this.dataset = {}; this.attrs = {}; this.words = ""; this.className = ""; this.style = { setProperty() {}, removeProperty() {} }; this.classList = { set: new Set(), toggle: (c, on) => void (on ? this.classList.set.add(c) : this.classList.set.delete(c)), add: (c) => void this.classList.set.add(c) }; this.clientWidth = 800; this.clientHeight = 600; }
  get textContent() { return this.words + this.kids.map((k) => k.textContent).join(" "); }
  set textContent(t) { this.kids = []; this.words = t; }
  append(...k) { for (const x of k) { x.remove(); x.parentElement = this; this.kids.push(x); } }
  prepend(k) { k.remove(); k.parentElement = this; this.kids.unshift(k); }
  before(k) { k.remove(); k.parentElement = this.parentElement; const l = this.parentElement.kids; l.splice(l.indexOf(this), 0, k); }
  after(k) { this.before(k); }
  replaceChildren(...k) { this.kids = []; this.append(...k); }
  remove() { if (this.parentElement) this.parentElement.kids = this.parentElement.kids.filter((x) => x !== this); this.parentElement = null; }
  setAttribute(k, v) { this.attrs[k] = v; }
  removeAttribute(k) { delete this.attrs[k]; }
  addEventListener() {}
  get all() { return JSON.stringify([this.tag, this.attrs, this.dataset, this.textContent, this.kids.map((k) => k.all)]); }
}
const page = () => {
  const body = new El("body"), over = new El("canvas"), byId = {};
  body.append(over);
  globalThis.window = globalThis;
  globalThis.CSS = { supports: () => true };
  globalThis.matchMedia = () => ({ matches: false });
  globalThis.document = { createElement: (t) => new El(t), documentElement: new El("html"), head: { append: (e) => { byId[e.id] = e; } }, getElementById: (id) => byId[id] ?? null };
  return { body, over };
};
const host = async () => {
  const h = { open: true, streams: new Set(), title: "Zeppelin budget", messages: [{ id: "1", role: "user", content: "walrus question", createdAt: 1 }] };
  const s = http((q, r) => {
    h.asked = q.url;
    if (!h.open || q.headers.authorization !== `Bearer ${T("a")}`) { r.writeHead(h.why ?? 401, { "content-type": "application/json" }); return r.end('{"error":"ended"}'); }
    if (q.url.endsWith("/events")) { r.writeHead(200, { "content-type": "text/event-stream" }); r.write("event: ready\ndata: {}\n\n"); h.streams.add(r); return; }
    r.writeHead(200, { "content-type": "application/json" });
    r.end(JSON.stringify(q.url.endsWith("/me") ? { chat: { id: "c", title: h.title }, me: { id: "g", name: "Ana" }, busy: !!h.busy } : h.messages));
  });
  await new Promise((ok) => s.listen(0, "127.0.0.1", ok));
  h.url = `http://127.0.0.1:${s.address().port}`;
  h.say = (name, d) => h.streams.forEach((r) => r.write(`event: ${name}\ndata: ${JSON.stringify(d)}\n\n`));
  h.stop = () => { s.closeAllConnections(); s.close(); };
  return h;
};
const until = async (f, what) => { for (let i = 0; i < 100; i++) { if (f()) return; await new Promise((ok) => setTimeout(ok, 20)); } assert.fail(what); };

const vite = await createServer({ server: { middlewareMode: true, hmr: false, ws: false }, appType: "custom", logLevel: "error", optimizeDeps: { noDiscovery: true } });
after(() => vite.close());

for (const [how, shut] of [
  ["the stream says it ended", (h) => { h.open = false; h.say("ended", {}); }],
  ["the stream drops and the host answers 401", (h) => { h.open = false; h.streams.forEach((r) => r.end()); }],
  ["the stream drops and the host answers 423, locked", (h) => { h.open = false; h.why = 423; h.streams.forEach((r) => r.end()); }],
]) test(`mid-answer, ${how}: token, words and name are gone and the box is private`, async (t) => {
  const { body, over } = page(), h = await host(), { GuestCards } = await vite.ssrLoadModule("/src/guest/cards.ts"), store = await vite.ssrLoadModule("/src/guest/chats.ts");
  let ended = 0;
  t.after(() => { cards.drop(); h.stop(); });
  const cards = new GuestCards(h.url, over, { open() {}, changed() {}, ended: () => ended++ });
  const joined = { chat: "c", token: T("a"), code: "AAAA-BBBB-CCCC" }, item = { t: "chat", u: "box", chat: "", x: 0, y: 0, w: 260, h: 200 }, v = { x: 0, y: 0, z: 1 };
  store.keepChat(joined);
  cards.show([item], { box: "c" }, store.joinedChats(), v);
  assert.equal(cards.has("box"), false, "private until its words are here");
  await until(() => cards.has("box") && body.textContent.includes("walrus"), "the card came");
  h.busy = true;
  h.say("stream", { event: { type: "assistant_start", messageId: "2" } });
  h.say("stream", { event: { type: "token", delta: "ostrich " } });
  await until(() => body.textContent.includes("ostrich") && body.textContent.includes("Writing"), "it is live");
  assert.ok(!h.asked.includes(T("a")), "the token is in no address");
  shut(h);
  await until(() => ended === 1, "it heard");
  assert.equal(cards.has("box"), false);
  for (const w of ["walrus", "ostrich", "Zeppelin"]) assert.ok(!body.all.includes(w), w);
  assert.deepEqual(store.joinedChats(), []);
  assert.ok(!JSON.stringify([...box]).includes(T("a")));
  // An answer of the host's from before the end, still on its way, opens nothing.
  cards.show([item], { box: "c" }, store.joinedChats(), v);
  await new Promise((ok) => setTimeout(ok, 80));
  assert.equal(cards.size, 0);
  assert.ok(!body.all.includes("walrus"));
});

test("a tab nobody is looking at asks no chat how it is, every five seconds, for as long as it is open", async (t) => {
  const { over } = page(), { GuestCards } = await vite.ssrLoadModule("/src/guest/cards.ts"), real = [globalThis.setInterval, globalThis.fetch];
  let tick, asked = 0;
  globalThis.setInterval = (f) => { tick = f; return 0; };
  globalThis.fetch = (url, { signal } = {}) => { if (url.endsWith("/me")) asked++; return new Promise((_, no) => signal?.addEventListener("abort", () => no(new Error("stopped")))); };
  const cards = new GuestCards("http://h", over, { open() {}, changed() {}, ended() {} });
  t.after(() => { cards.drop(); [globalThis.setInterval, globalThis.fetch] = real; });
  const chats = [..."1234"].map((c) => ({ chat: c, token: T(c), code: "" })); // three are followed live, the fourth is asked
  cards.show(chats.map(({ chat }, i) => ({ t: "chat", u: `b${chat}`, chat: "", x: i * 200, y: 0, w: 180, h: 100 })), Object.fromEntries(chats.map(({ chat }) => [`b${chat}`, chat])), chats, { x: 0, y: 0, z: 1 });
  asked = 0;
  document.hidden = true; tick();
  assert.equal(asked, 0);
  document.hidden = false; tick();
  assert.equal(asked, 1);
});

test("a stream that drops while the chat is still shared opens again", async (t) => {
  const h = await host(), stop = new AbortController();
  let ready = 0, shut = 0;
  t.after(() => { stop.abort(); h.stop(); });
  void follow(`${h.url}/events`, T("a"), stop.signal, (n) => n === "ready" && ready++, () => shut++);
  await until(() => ready === 1, "open");
  h.streams.forEach((r) => r.end());
  await until(() => ready === 2, "open again");
  assert.equal(shut, 0);
});

test("a page that asks to hear of a drop hears of each, and why its stream was refused", async (t) => {
  const h = await host(), stop = new AbortController(), told = [];
  let ready = 0;
  t.after(() => { stop.abort(); h.stop(); });
  const listen = () => void follow(`${h.url}/events`, T("a"), stop.signal, (n) => n === "ready" && ready++, (status) => told.push(status), () => { told.push("dropped"); });
  listen();
  await until(() => ready === 1, "open");
  h.streams.forEach((r) => r.end());
  await until(() => told.length === 1, "never told");
  Object.assign(h, { open: false, why: 423 });
  listen();
  await until(() => told.length === 2, "never told why");
  assert.deepEqual(told, ["dropped", 423]);
});

test("the chat's page and the board's follow their stream the same way", async () => {
  const { readFileSync } = await import("node:fs");
  for (const f of ["chat.tsx", "board.ts"]) {
    const page = readFileSync(new URL(`../src/guest/${f}`, import.meta.url), "utf8");
    assert.ok(page.includes("void follow(`${API}/api/guest/events`, token,") && !page.includes("EventSource"), f);
  }
});

test("a code opened on the wrong page (a board's on the chat page, or the other way) hands the seat over, so nobody joins twice", async () => {
  const { readFileSync } = await import("node:fs");
  const src = (f) => readFileSync(new URL(`../src/guest/${f}`, import.meta.url), "utf8");
  assert.match(src("chat.tsx"), /remember\(BOARD_KEY, JSON\.stringify\(\{ token: r\.body\.token, code \}\)\);\s*return location\.replace\(`\/guest\/board#/);
  assert.match(src("board.ts"), /beOn\(r\.token, code\); location\.replace\(`\/guest#/);
});

test("an address whose code can't be read opens the page with an empty code, never a blank page", () => {
  const was = globalThis.location;
  try {
    globalThis.location = { hash: "#%E0%A4%A" };
    assert.equal(linkCode(), "");
    globalThis.location = { hash: "#AAAA-BBBB%2DCCCC" };
    assert.equal(linkCode(), "AAAA-BBBB-CCCC");
  } finally { globalThis.location = was; }
});

test("a stream that goes silent is taken for dead and opened again; one with only keep-alives is not", async (t) => {
  const h = await host(), stop = new AbortController();
  let ready = 0, dropped = 0;
  const beat = setInterval(() => h.streams.forEach((r) => r.write(":\n\n")), 50);
  t.after(() => { clearInterval(beat); stop.abort(); h.stop(); });
  void follow(`${h.url}/events`, T("a"), stop.signal, (n) => n === "ready" && ready++, () => {}, () => { dropped++; }, 400);
  await until(() => ready === 1, "open");
  await new Promise((ok) => setTimeout(ok, 900));
  assert.deepEqual([ready, dropped], [1, 0]);
  clearInterval(beat);
  await until(() => dropped === 1, "never noticed");
  await until(() => h.streams.size === 1 && [...h.streams][0].destroyed, "the dead one is let go");
});
