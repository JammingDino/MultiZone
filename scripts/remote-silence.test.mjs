// What the outside review found in the phone's connection (T477): a computer that says nothing is given up, one that is slow
// is waited for, a lost answer is asked for again only with its key and of a computer that keeps keys, and CRLF frames are read.
import test from "node:test";
import assert from "node:assert/strict";
import { build } from "esbuild";

const root = new URL("..", import.meta.url).pathname;
const listen = () => {}, kept = new Map();
globalThis.localStorage = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => kept.set(k, v), removeItem: (k) => kept.delete(k), key: (i) => [...kept.keys()][i] ?? null, get length() { return kept.size; } };
globalThis.location = { hash: "", search: "", protocol: "tauri:", port: "", origin: "tauri://localhost" };
globalThis.document = { addEventListener: listen, visibilityState: "visible" };
globalThis.window = { addEventListener: listen, __TAURI_INTERNALS__: { invoke: async () => null } };
const { outputFiles } = await build({ entryPoints: [root + "src/lib/remote/transport.ts"], bundle: true, write: false, format: "esm", alias: { "@": root + "src" }, define: { "import.meta.env.DEV": "false" } });
const t = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].contents).toString("base64"));

const silent = (_, { signal } = {}) => new Promise((_, no) => signal?.addEventListener("abort", () => no(new Error("aborted"))));
let route; // what the computer does with everything but pairing and the event stream
let stream = silent; // the app opens this one by itself, at any moment on a busy machine
globalThis.fetch = async (url, init = {}) => (url.endsWith("/api/pair") ? Response.json({ token: "tok", deviceId: "d", deviceName: "Phone" }) : (url.endsWith("/api/events") ? stream : route)(url, init));
await t.pair({ baseUrl: "http://10.0.0.5:8765", name: "Phone", platform: "android", code: "111111" });

/** Moves the mocked clock on a second at a time, letting what each timer starts run. */
async function pass(ctx, secs) {
  for (let i = 0; i < secs; i++) { ctx.mock.timers.tick(1000); for (let j = 0; j < 30; j++) await new Promise((r) => setImmediate(r)); }
}
function watch(p) {
  const at = { done: false };
  p.then((v) => Object.assign(at, { done: true, value: v }), (e) => Object.assign(at, { done: true, error: e }));
  return at;
}
/** Node's fake clock clears by place in its queue: a timer left from the test before, cleared late, takes out one of this test's. */
function clock(ctx) {
  ctx.mock.timers.enable({ apis: ["setTimeout", "Date"], now: 1e12 });
  const { setTimeout: set, clearTimeout: clear } = globalThis, mine = new WeakSet();
  globalThis.setTimeout = (...a) => { const timer = set(...a); mine.add(timer); return timer; };
  globalThis.clearTimeout = (timer) => { if (timer && mine.has(timer)) clear(timer); };
}

test("an ordinary request to a computer that says nothing is given up, a save of a board too", async (ctx) => {
  clock(ctx);
  route = silent;
  const read = watch(t.invoke("list_tags")), save = watch(t.invokeJson("update_board", "update_board_raw", { id: "b" }, new Blob(["{}"])));
  await pass(ctx, 45);
  for (const a of [read, save]) { assert.ok(a.done, "still waiting after 45 s"); assert.match(String(a.error), /Failed to fetch/); }
});

test("a computer that is there is waited for, however long the work or the answer takes", async (ctx) => {
  clock(ctx);
  let start, feed;
  route = (url) => url.endsWith("/api/health") ? Response.json({ version: "0.23.18" })
    : new Promise((ok) => { start = () => ok(new Response(new ReadableStream({ start: (c) => { feed = c; } }))); });
  const read = watch(t.invoke("list_tags"));
  await pass(ctx, 180); // three minutes of work before the answer starts
  assert.equal(read.done, false, String(read.error));
  start();
  await pass(ctx, 1);
  // Then a slow link: two minutes of words, a piece every fifteen seconds.
  const words = '[{"id":"a"}]';
  for (let i = 0; i < 8; i++) { feed.enqueue(new TextEncoder().encode(words.slice(i, i === 7 ? undefined : i + 1))); await pass(ctx, 15); }
  assert.equal(read.done, false, String(read.error));
  feed.close();
  await pass(ctx, 1);
  assert.deepEqual(read.value, [{ id: "a" }]);
});

test("a large save still on its way is waited for on a link too slow for any question, and given up once it stands still (T494)", async (ctx) => {
  clock(ctx);
  let x;
  globalThis.XMLHttpRequest = class {
    upload = {}; status = 200; responseText = "{}";
    constructor() { x = this; }
    open() {} setRequestHeader() {} send() {}
    getResponseHeader() { return this.type ?? "application/json"; }
    abort() { this.onabort?.(); }
  };
  route = silent;
  const big = "x".repeat(6_000_000), save = () => watch(t.invokeJson("update_board", "update_board_raw", { id: "b" }, new Blob([big])));
  const slow = save();
  for (let i = 0; i < 5; i++) { await pass(ctx, 120); x.upload.onprogress(); } // ten minutes of it
  await pass(ctx, 120);
  assert.equal(slow.done, false, String(slow.error));
  x.onload();
  await pass(ctx, 1);
  assert.deepEqual([slow.done, slow.error], [true, undefined]);
  const dead = save();
  await pass(ctx, 160);
  assert.match(String(dead.error), /Failed to fetch/);
  // One that fits in the buffers on the way has the time it takes from there.
  const small = watch(t.invokeJson("update_board", "update_board_raw", { id: "b" }, new Blob([big.slice(0, 400_000)])));
  await pass(ctx, 29);
  assert.equal(small.done, false);
  await pass(ctx, 20);
  assert.ok(small.error);

  // A message with pictures: held when it stands still, not while it moves; its answer is a stream nobody reads.
  const message = () => watch(t.invoke("send_message", { chatId: "c", parts: [{ type: "text", text: big }] }));
  const sent = message();
  for (let i = 0; i < 5; i++) { await pass(ctx, 120); x.upload.onprogress(); }
  assert.equal(sent.done, false, String(sent.error));
  x.type = "text/event-stream"; x.readyState = 2; x.onreadystatechange();
  await pass(ctx, 1);
  assert.deepEqual([sent.done, sent.error], [true, undefined]);
  const held = message();
  await pass(ctx, 135);
  assert.match(String(held.error), /Failed to fetch/);
});

test("words that stop coming end the wait", async (ctx) => {
  clock(ctx);
  route = (url) => url.endsWith("/api/health") ? Response.json({ version: "0.23.18" }) : new Response(new ReadableStream({}));
  const read = watch(t.invoke("list_tags"));
  await pass(ctx, 25);
  assert.match(String(read.error), /Failed to fetch/);
});

test("a change whose answer was lost is asked once more with the same key, of a computer that keeps keys", async (ctx) => {
  for (const [version, times] of [["0.23.18", 2], ["0.23.13", 1], [undefined, 1]]) {
    clock(ctx);
    const keys = [];
    route = (url, init) => {
      if (url.endsWith("/api/health")) return Response.json({ version });
      keys.push(init.headers["X-Once-Key"]);
      if (keys.length === 1) throw new TypeError("Failed to fetch");
      return Response.json({});
    };
    const made = watch(t.invoke("create_goal", { goal: { description: String(version) } }));
    await pass(ctx, 5);
    assert.equal(keys.length, times, String(version));
    assert.equal(!made.error, times === 2);
    assert.equal(new Set(keys).size, 1);
    assert.ok(keys[0]);
    ctx.mock.timers.reset();
  }
});

test("a read carries no key and is not asked again by itself", async (ctx) => {
  clock(ctx);
  let asked = 0;
  route = (url) => { if (url.endsWith("/api/health")) return Response.json({ version: "0.23.18" }); asked++; throw new TypeError("Failed to fetch"); };
  const read = watch(t.invoke("list_tags"));
  await pass(ctx, 5);
  assert.ok(read.error);
  assert.equal(asked, 1);
});

test("fifty answers awaited ask once whether the computer is there, not fifty times (T494)", async (ctx) => {
  clock(ctx);
  let asked = 0;
  route = (url, init) => { if (url.endsWith("/api/health")) asked++; return silent(url, init); };
  const reads = Array.from({ length: 50 }, (_, i) => watch(t.invoke("get_messages", { chatId: `c${i}` })));
  await pass(ctx, 30);
  assert.ok(reads.every((r) => r.error));
  assert.ok(asked <= 2 + 12, `${asked}`); // the stream's own tries ask six at a time
});

test("a link that is back is found in one try, though the browser still holds six connections that died (T494)", async (ctx) => {
  clock(ctx);
  let dead = Infinity;
  const onOne = (answer) => (url, init) => (dead > 0 ? (dead--, silent(url, init)) : answer());
  route = onOne(() => Response.json({ version: "0.23.20" }));
  stream = onOne(() => new Response(new ReadableStream({ start: (c) => c.enqueue(new TextEncoder().encode("event: ready\ndata: {}\n\n")) })));
  await t.listen("x", () => {});
  t.retryNow();
  await pass(ctx, 30);
  assert.equal(t.connection(), "offline");
  dead = 6;
  await pass(ctx, 30); // at most the try under way, the longest pause, and one try
  assert.equal(t.connection(), "live");
  stream = silent;
});

test("frames ended with CRLF are read, one cut across two reads too", async () => {
  const bytes = (s) => new TextEncoder().encode(s), heard = [];
  stream = (url) => url.endsWith("/api/events")
    ? new Response(new ReadableStream({ start: (c) => { for (const piece of ['event: x\r\ndata: {"n":1}\r\n\r', '\nevent: x\r\ndata: {"n":2}\r', "\n\r\n"]) c.enqueue(bytes(piece)); c.close(); } }))
    : Response.json({});
  await t.listen("x", (e) => heard.push(e.payload.n));
  t.retryNow(); // pairing started the stream already, and it waits between tries
  for (let i = 0; i < 100 && heard.length < 2; i++) await new Promise((r) => setTimeout(r, 50)); // a busy machine takes longer
  t.disconnect();
  assert.deepEqual(heard, [1, 2]);
});
