// A guest's second question from the same open page (REAL_MODEL_CHECK part 4): the chat page stayed "busy" for good
// when the stream missed the turn's "done", and then dropped every later send without a word. Runs the page's own
// script (src-tauri/src/remote/guest.html) against a fake DOM, fake server and fake event stream.
import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import vm from "node:vm";

const html = fs.readFileSync(new URL("../src-tauri/src/remote/guest.html", import.meta.url), "utf8");
const script = html.match(/<script>([\s\S]*)<\/script>/)[1];

function el() {
  const own = {}, listeners = {};
  const f = function () { return p; };
  const p = new Proxy(f, {
    get: (_t, k) => (k === "addEventListener" ? (n, fn) => { (listeners[n] ??= []).push(fn); } : k === "fire" ? (n, ev) => listeners[n]?.forEach((fn) => fn(ev)) : k in own ? own[k] : p),
    set: (_t, k, v) => { own[k] = v; return true; },
    apply: () => p,
  });
  return p;
}

async function page({ busy }) {
  const els = {}, sent = [], streams = [];
  const server = { busy, post: () => ({ status: 202, body: { ok: true } }) };
  const reply = (status, body) => ({ ok: status < 300, status, json: async () => body });
  const doc = { getElementById: (id) => (els[id] ??= el()), querySelector: () => null, createElement: () => el(), title: "" };
  const fetch = async (path, o = {}) => {
    if (path === "/api/guest/me") return reply(200, { me: { id: "g", name: "Ana" }, chat: { title: "T" }, people: [], busy: server.busy });
    if (path === "/api/guest/messages" && o.method === "POST") { sent.push(JSON.parse(o.body).text); const r = server.post(); return reply(r.status, r.body); }
    if (path === "/api/guest/messages") { server.reads = (server.reads ?? 0) + 1; return reply(200, []); }
    return reply(204, {});
  };
  class ES { constructor() { this.l = {}; streams.push(this); } addEventListener(n, f) { this.l[n] = f; } close() {} emit(n, d) { this.l[n]?.({ data: JSON.stringify(d) }); } }
  const ctx = { document: doc, fetch, EventSource: ES, CSS: { escape: (s) => s }, setTimeout, clearTimeout, history: { replaceState() {} }, addEventListener() {},
    localStorage: { getItem: () => "tok", setItem() {}, removeItem() {} }, location: { hash: "", pathname: "/" } };
  vm.runInNewContext(script, ctx);
  await new Promise((r) => setTimeout(r, 20));
  const submit = async (text) => { els.text.value = text; await els.say.fire("submit", { preventDefault() {} }); await new Promise((r) => setTimeout(r, 20)); };
  return { els, sent, streams, server, submit };
}

test("after a missed done, reconnecting frees the page and the next question is sent", async () => {
  const p = await page({ busy: false });
  await p.submit("first");
  assert.deepEqual(p.sent, ["first"]);
  await p.submit("second"); // the page still thinks the agent is answering
  assert.deepEqual(p.sent, ["first"]);
  assert.match(p.els.notice.textContent, /still answering/); // said plainly, not dropped
  p.streams[0].emit("ready", {}); // the stream came back; the agent finished while it was down
  await new Promise((r) => setTimeout(r, 20));
  assert.equal(p.els.sendBtn.disabled, false);
  await p.submit("second");
  assert.deepEqual(p.sent, ["first", "second"]);
});

test("a page opened mid-answer knows it, and a refusal from the host is shown", async () => {
  const p = await page({ busy: true });
  assert.equal(p.els.sendBtn.disabled, true);
  p.server.busy = false;
  p.streams[0].emit("ready", {});
  await new Promise((r) => setTimeout(r, 20));
  p.server.post = () => ({ status: 402, body: { error: "daily limit reached" } });
  await p.submit("hello");
  assert.equal(p.els.notice.textContent, "daily limit reached");
  assert.equal(p.els.sendBtn.disabled, false);
});

test("a reconnect re-reads the messages, which arrived while the stream was down", async () => {
  const p = await page({ busy: false });
  const before = p.server.reads;
  p.streams[0].emit("ready", {});
  await new Promise((r) => setTimeout(r, 20));
  assert.equal(p.server.reads, before + 1);
});
