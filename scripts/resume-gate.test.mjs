// Coming back to the window re-reads the lists only after a real absence, and one catch-up at a time.
import test from "node:test";
import assert from "node:assert/strict";
import { createResumeGate } from "../src/lib/resumeGate.ts";

test("a quick tab switch does not trigger a catch-up; a locked phone does", () => {
  let t = 1000;
  const g = createResumeGate(3000, () => t);
  g.hidden(); t += 500;
  assert.equal(g.visible(), false, "back after half a second");
  g.hidden(); t += 5000;
  assert.equal(g.visible(), true, "back after five seconds");
  assert.equal(g.visible(), false, "and only once per absence");
});

test("a second return during a catch-up waits", async () => {
  let t = 100;
  const g = createResumeGate(1000, () => t);
  g.hidden(); t += 2000;
  assert.equal(g.visible(), true);
  let release;
  const running = g.run(() => new Promise((r) => (release = r)));
  g.hidden(); t += 2000;
  assert.equal(g.visible(), false, "one is already running");
  release(); await running;
  g.hidden(); t += 2000;
  assert.equal(g.visible(), true);
});
