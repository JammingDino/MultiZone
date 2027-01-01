// The computer did it, and the link dropped before it could say so (lib/remote/transport.ts, guest/once.ts): asked again, it is
// the same request. A computer that says nothing is given up in seconds, and one that signed this device out leaves nothing here.
import test from "node:test";
import assert from "node:assert/strict";
import { build } from "esbuild";

const root = new URL("..", import.meta.url).pathname;
const load = async (file) => {
  const { outputFiles } = await build({ entryPoints: [root + file], bundle: true, write: false, format: "esm", alias: { "@": root + "src" }, define: { "import.meta.env.DEV": "false" } });
  return import("data:text/javascript;base64," + Buffer.from(outputFiles[0].contents).toString("base64"));
};
const listen = () => {}, kept = new Map();
globalThis.localStorage = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => kept.set(k, v), removeItem: (k) => kept.delete(k), key: (i) => [...kept.keys()][i] ?? null, get length() { return kept.size; } };
globalThis.location = { hash: "", search: "", protocol: "tauri:", port: "", origin: "tauri://localhost" };
globalThis.document = { addEventListener: listen, visibilityState: "visible" };
globalThis.window = { addEventListener: listen, __TAURI_INTERNALS__: { invoke: async () => null } };
const until = async (what) => { for (let i = 0; i < 300 && !what(); i++) await new Promise((r) => setTimeout(r, 10)); assert.ok(what()); };

const t = await load("src/lib/remote/transport.ts");
const computer = { baseUrl: "http://10.0.0.5:8765", name: "Phone", platform: "android" };
/** Nobody there: no answer until it is given up. */
const silent = (_, { signal } = {}) => new Promise((_, no) => signal?.addEventListener("abort", () => no(new Error("aborted"))));
const lost = () => { throw new TypeError("Failed to fetch"); };

/** A computer that keeps answers by key, as `once` in api/mod.rs does. `drop`: how many answers get lost on the way. */
function pairs(drop) {
  const made = new Map(), asked = [];
  globalThis.fetch = async (url, init = {}) => {
    if (!url.endsWith("/api/pair")) return silent(url, init);
    const key = init.headers["X-Once-Key"] ?? Symbol();
    asked.push(key);
    let body = made.get(key);
    if (!body && made.size) return Response.json({ error: "your computer isn't showing a pairing code" }, { status: 400 });
    if (!body) made.set(key, (body = { token: "tok", deviceId: `d${made.size}`, deviceName: "Phone" }));
    return drop-- > 0 ? lost() : Response.json(body);
  };
  return { made, asked };
}

test("a pairing whose answer was lost is paired all the same, and one device is made", async () => {
  const { made } = pairs(1);
  assert.equal((await t.pair({ ...computer, code: "111111" })).deviceId, "d0");
  assert.equal(made.size, 1);
});

test("the same code typed again after a longer drop is the same pairing; another code is another", async () => {
  const { made, asked } = pairs(2);
  await assert.rejects(t.pair({ ...computer, code: "222222" }), /Failed to fetch/);
  assert.equal((await t.pair({ ...computer, code: "222222" })).deviceId, "d0");
  assert.equal(made.size, 1);
  await assert.rejects(t.pair({ ...computer, code: "333333" }), /isn't showing/);
  assert.notEqual(asked.at(-1), asked[0]);
});

test("a computer that says nothing is given up in seconds, in the words of a dead network", async (ctx) => {
  ctx.mock.timers.enable({ apis: ["setTimeout"] });
  globalThis.fetch = silent;
  const asks = t.requestPairingCode(computer);
  let done = false;
  asks.catch(() => {}).finally(() => { done = true; });
  ctx.mock.timers.tick(8000);
  for (let i = 0; i < 20; i++) await Promise.resolve();
  assert.ok(done, "still asking after eight seconds");
  await assert.rejects(asks, /Failed to fetch/);
});

test("signed out by the computer, the page keeps none of its answers", async () => {
  const chats = JSON.stringify([{ id: "c", title: "x".repeat(2000) }]), had = [];
  let out = false;
  globalThis.fetch = async (url, init = {}) => {
    if (url.endsWith("/api/pair")) return Response.json({ token: "tok", deviceId: "same", deviceName: "Phone" });
    if (url.endsWith("/api/events")) return out ? Response.json({ error: "revoked" }, { status: 401 }) : silent(url, init);
    if (url.endsWith("/api/health")) return Response.json({});
    had.push(init.headers["If-None-Match"]);
    return new Response(chats, { headers: { ETag: '"1"' } });
  };
  const signIn = (code) => t.pair({ ...computer, code });
  await signIn("444444");
  await t.invoke("list_tags");
  await t.invoke("list_tags");
  out = true;
  t.retryNow();
  await until(() => !t.currentSession());
  out = false;
  await signIn("555555");
  await t.invoke("list_tags");
  assert.deepEqual(had, [undefined, '"1"', undefined]);
  t.disconnect();
});

test("a press that makes something, pressed again after its answer was lost, is the same press (T333)", async () => {
  const keys = [];
  let link = true, status = 200;
  globalThis.fetch = async (url, init = {}) => {
    if (url.endsWith("/api/pair")) return Response.json({ token: "tok", deviceId: "d", deviceName: "Phone" });
    if (url.endsWith("/api/health")) return Response.json({});
    if (url.endsWith("/api/events")) return silent(url, init);
    keys.push(init.headers["X-Once-Key"]);
    return link ? Response.json({ id: "x" }, { status }) : lost();
  };
  await t.pair({ ...computer, code: "666666" });
  const goal = (description) => t.invoke("create_goal", { goal: { description } }), same = () => keys.at(-1) === keys.at(-2);
  link = false;
  await assert.rejects(goal("a"));
  await assert.rejects(goal("a"));
  assert.ok(same());
  link = true; status = 502;
  await assert.rejects(goal("a"));
  assert.ok(same());
  status = 200;
  await goal("a");
  assert.ok(same(), "something in between answered for the computer: not heard yet");
  await goal("a");
  assert.ok(!same(), "answered: the next is another");
  // Saved with no id it makes one each time; with one, saving A, B and A again is three saves.
  for (const [args, is] of [[{ memory: { content: "m" } }, true], [{ memory: { id: "m", content: "m" } }, false]]) {
    link = false;
    await assert.rejects(t.invoke("upsert_memory", args));
    await assert.rejects(t.invoke("upsert_memory", args));
    assert.equal(same(), is);
  }
  await assert.rejects(goal("b"));
  const lostKey = keys.at(-1);
  link = true;
  await t.invoke("delete_goal", { id: "x", deleteBoard: false });
  await goal("b");
  assert.notEqual(keys.at(-1), lostKey, "it was seen and deleted meanwhile: this one is new");
  t.disconnect();
});

test("a guest's join or message goes again by itself, and pressed again it is still the same one", async () => {
  const { askOnce } = await load("src/guest/once.ts");
  const keys = [];
  let drop = 3;
  globalThis.fetch = async (_, init) => { keys.push(init.headers["X-Once-Key"]); return drop-- > 0 ? lost() : Response.json({}); };
  const say = (text) => askOnce("/api/guest/messages", { method: "POST", headers: { Authorization: "Bearer g" }, body: JSON.stringify({ text }) });
  await assert.rejects(say("yes"));
  await say("yes"); // the fourth try got through
  assert.equal(new Set(keys).size, 1);
  assert.equal(keys.length, 4);
  // A hotel's sign-in page on the way is no answer of the host's (T470).
  const host = globalThis.fetch;
  globalThis.fetch = async (_, init) => { keys.push(init.headers["X-Once-Key"]); return new Response("<html>Sign in</html>", { headers: { "Content-Type": "text/html" } }); };
  await assert.rejects(say("maybe"), /Failed to fetch/);
  globalThis.fetch = host;
  await say("maybe");
  assert.equal(new Set(keys.splice(4)).size, 1, "said again once the page is gone, it is still the same one");
  await say("yes");
  assert.notEqual(keys[4], keys[0], "answered: the next is another");
});

test("a hotel's sign-in page is not the computer's answer: nothing counts as sent, and no list becomes a page (T470)", async () => {
  const page = (status = 200) => new Response("<!DOCTYPE html><title>Welcome to our Wi-Fi</title>", { status, headers: { "Content-Type": "text/html; charset=utf-8" } });
  let hotel = false;
  globalThis.fetch = async (url, init = {}) => {
    if (hotel) return page();
    if (url.endsWith("/api/pair")) return Response.json({ token: "tok", deviceId: "h", deviceName: "Phone" });
    if (url.endsWith("/api/health")) return Response.json({});
    if (url.endsWith("/api/events")) return silent(url, init);
    return Response.json([]);
  };
  await t.pair({ ...computer, code: "777777" });
  hotel = true;
  try {
    await assert.rejects(t.invoke("send_message", { chatId: "c", content: "hello" }), /Failed to fetch/);
    await assert.rejects(t.invoke("list_tags"), /Failed to fetch/);
    await assert.rejects(t.requestPairingCode(computer), /Failed to fetch/);
    t.retryNow();
    await until(() => t.connection() === "offline");
    hotel = false;
    assert.deepEqual(await t.invoke("list_tags"), []);
  } finally { t.disconnect(); }
});

test("a text answer arrives as text, also when it is empty or reads as JSON (T495)", async () => {
  let diff = "";
  globalThis.fetch = async (url, init) => {
    if (url.endsWith("/api/pair")) return Response.json({ token: "tok", deviceId: "d", deviceName: "Phone" });
    return url.endsWith("/diff") ? new Response(diff, { headers: { "Content-Type": "text/x-diff; charset=utf-8" } }) : silent(url, init);
  };
  await t.pair({ ...computer, code: "777777" });
  const ask = () => t.invoke("compete_diff", { id: "r", k: 1 });
  assert.equal(await ask(), "", "a candidate that changed nothing");
  diff = "42";
  assert.equal(await ask(), "42");
  t.disconnect();
});
