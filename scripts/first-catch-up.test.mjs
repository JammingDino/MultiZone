// Opening the page reads every list once: the stream coming up reads them again only when something may have been missed.
import test from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { build } from "esbuild";

const root = new URL("..", import.meta.url).pathname;
const { outputFiles } = await build({ entryPoints: [root + "src/lib/remote/transport.ts"], bundle: true, write: false, format: "esm", define: { "import.meta.env.DEV": "false" } });
let nth = 0;

/** A page of a paired phone, whose computer says `ready` to each connection in turn and then `after`. */
async function page(ctx, { ready, after = "", broken = false }) {
  const open = new Set();
  let n = 0;
  const server = createServer((q, r) => {
    if (q.url !== "/api/events") return broken && q.url === "/api/chats" ? q.socket.destroy() : r.end("[]");
    r.writeHead(200, { "content-type": "text/event-stream" });
    r.write(`event: ready\ndata: ${JSON.stringify(ready[Math.min(n++, ready.length - 1)])}\n\n${after}`);
    open.add(r);
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  ctx.after(() => { t.disconnect(); server.closeAllConnections(); server.close(); });
  const baseUrl = `http://127.0.0.1:${server.address().port}`, kept = new Map();
  globalThis.localStorage = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, v), removeItem: (k) => void kept.delete(k) };
  kept.set("multizone.remote.connections", JSON.stringify([{ id: "d", baseUrl, token: "t", deviceName: "phone", label: "here" }]));
  kept.set("multizone.remote.activeConnection", JSON.stringify("d"));
  globalThis.location = { hash: "", search: "", protocol: "tauri:", port: "", origin: "tauri://localhost" };
  globalThis.document = { addEventListener() {}, visibilityState: "visible" };
  globalThis.window = { addEventListener() {} };
  const t = await import(`data:text/javascript;base64,${Buffer.from(`${outputFiles[0].text}\n//${nth++}`).toString("base64")}`);
  assert.ok(t.currentSession(), "paired");
  const live = () => new Promise((r) => { const off = t.onConnectionChange((s) => { if (s === "live") { r(); queueMicrotask(() => off()); } }); });
  return { t, live, drop: () => open.forEach((r) => { open.delete(r); r.end(); }) };
}
const start = (p) => { void p.t.listen("chats-changed", () => {}); return p.live(); };

test("nothing happened since the page began: not read again, but it is after a drop", async (ctx) => {
  const p = await page(ctx, { ready: [{ quietMs: 9e9 }] });
  await start(p);
  assert.equal(p.t.missedEvents(), false);
  p.drop();
  await new Promise((r) => { const off = p.t.onConnectionChange((s) => { if (s === "offline") { r(); queueMicrotask(() => off()); } }); });
  await p.live();
  assert.equal(p.t.missedEvents(), true, "the stream has no replay");
  assert.equal(p.t.missedEvents(), false, "said once");
});

test("a change while the page was loading, or a computer that doesn't say: read again", async (ctx) => {
  for (const ready of [{ quietMs: 0 }, {}]) {
    const p = await page(ctx, { ready: [ready] });
    await start(p);
    assert.equal(p.t.missedEvents(), true, JSON.stringify(ready));
  }
});

test("an event before the app listens, and a list that never came: read again", async (ctx) => {
  const early = await page(ctx, { ready: [{ quietMs: 9e9 }], after: 'event: goals-changed\ndata: {"id":"g"}\n\n' });
  await start(early);
  await new Promise((r) => setTimeout(r, 50));
  assert.equal(early.t.missedEvents(), true);
  const cut = await page(ctx, { ready: [{ quietMs: 9e9 }], broken: true });
  await start(cut);
  await assert.rejects(cut.t.invoke("list_chats"));
  assert.equal(cut.t.missedEvents(), true);
});
