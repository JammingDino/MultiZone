// A silent event stream is given up on, so the phone reconnects (src/lib/remote/stall.ts).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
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
