import { test } from "node:test";
import assert from "node:assert/strict";
import { watchAway } from "../src/lib/remote/away.ts";

test("a short drop says nothing; a long one says so once, until the stream is live again", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  let say;
  const told = [];
  watchAway((fn) => ((say = fn), () => {}), (a) => told.push(a));
  say("offline");
  t.mock.timers.tick(3000);
  say("live");
  t.mock.timers.tick(10_000);
  assert.deepEqual(told, []);
  say("offline");
  t.mock.timers.tick(3000);
  say("connecting"); // Try again
  say("offline");
  t.mock.timers.tick(2000);
  assert.deepEqual(told, [true], "counted from when it first went");
  t.mock.timers.tick(20_000);
  say("live");
  assert.deepEqual(told, [true, false]);
});
