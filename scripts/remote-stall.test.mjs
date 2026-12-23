// A silent event stream is given up on, so the phone reconnects (src/lib/remote/stall.ts).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { build } from "esbuild";
import { readWithin, STALL_MS } from "../src/lib/remote/stall.ts";

test("a chunk that arrives in time is read", async () => {
  const s = new ReadableStream({ start: (c) => c.enqueue("ok") });
  assert.deepEqual(await readWithin(s.getReader(), 1000), { done: false, value: "ok" });
});

test("a stream that says nothing is cancelled and the read rejects", async () => {
  let cancelled = false;
  const s = new ReadableStream({ cancel: () => { cancelled = true; } });
  await assert.rejects(readWithin(s.getReader(), 20), /stalled/);
  assert.equal(cancelled, true);
});

test("the phone gives up after three of the desktop's keep-alives", () => {
  const secs = Number(readFileSync(new URL("../src-tauri/src/api/events.rs", import.meta.url), "utf8").match(/KEEPALIVE_SECS: u64 = (\d+);/)[1]);
  assert.equal(STALL_MS, secs * 3 * 1000);
});

test("each time the phone wakes it has one event stream, not one more", async () => {
  const { outputFiles } = await build({ entryPoints: [new URL("../src/lib/remote/transport.ts", import.meta.url).pathname], bundle: true, write: false, format: "esm", define: { "import.meta.env.DEV": "false" } });
  let over = false;
  const open = new Set(), listen = () => {}, local = JSON.stringify({ baseUrl: "http://127.0.0.1:1", token: "t" });
  globalThis.localStorage = { getItem: (k) => (k === "multizone.local.session" ? local : null), setItem() {}, removeItem() {} };
  globalThis.location = { hash: "", search: "", protocol: "http:", port: "1", origin: "http://127.0.0.1:1", pathname: "/" };
  globalThis.document = { addEventListener: listen, visibilityState: "visible" };
  globalThis.window = { addEventListener: listen };
  globalThis.fetch = async (u, o) => {
    if (!String(u).endsWith("/api/events")) return new Response("{}");
    if (over) return new Response("", { status: 401 });
    const body = new ReadableStream({ start: (c) => { open.add(c); o.signal.addEventListener("abort", () => { open.delete(c); c.error(new Error("aborted")); }); } });
    return new Response(body);
  };
  const { retryNow, listen: hear } = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].contents).toString("base64"));
  await hear("x", () => {});
  const later = (ms) => new Promise((r) => setTimeout(r, ms));
  await later(20);
  assert.equal(open.size, 1);
  for (let i = 0; i < 3; i++) retryNow(); // what coming back to the page, or back online, does
  await later(2300); // past the wait before a dropped stream is tried again
  const n = open.size;
  over = true; // the app has quit: every loop ends, or the run would not
  for (const c of [...open]) { open.delete(c); c.error(new Error("quit")); }
  assert.equal(n, 1);
});
