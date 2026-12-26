// Chat locks (0.20): a lock covers the chat's branches and sub-agents, and an
// opened lock opens all of them.

import test from "node:test";
import assert from "node:assert/strict";
import { lockRoot, isLockedNow, idleMinutes, idleExpired, DEFAULT_IDLE_MINUTES } from "../src/lib/chatLock.ts";

const chats = [
  { id: "a", parentChatId: null, lockKind: "app" },
  { id: "a-branch", parentChatId: "a", lockKind: null },
  { id: "a-sub", parentChatId: "a-branch" },
  { id: "b", parentChatId: null, lockKind: null },
  { id: "b-own", parentChatId: "b", lockKind: "chat" },
];

test("a lock covers descendants and nothing above or beside it", () => {
  assert.equal(lockRoot(chats, "a-sub"), "a");
  assert.equal(lockRoot(chats, "b"), null);
  assert.equal(lockRoot(chats, "b-own"), "b-own");
  assert.equal(lockRoot(chats, "missing"), null);
});

test("opening the root opens the family", () => {
  assert.equal(isLockedNow(chats, "a-sub", []), true);
  assert.equal(isLockedNow(chats, "a-sub", ["a"]), false);
  assert.equal(isLockedNow(chats, "b", []), false);
});

test("a parent cycle cannot hang the walk", () => {
  const loop = [{ id: "x", parentChatId: "y" }, { id: "y", parentChatId: "x" }];
  assert.equal(lockRoot(loop, "x"), null);
});

test("the idle time reads like Rust's: whole minutes in range, else the default", () => {
  assert.equal(idleMinutes(undefined), DEFAULT_IDLE_MINUTES);
  assert.equal(idleMinutes(0), 0);
  assert.equal(idleMinutes(30), 30);
  for (const bad of ["never", -1, 99999, 2.5, null]) assert.equal(idleMinutes(bad), DEFAULT_IDLE_MINUTES, String(bad));
});

test("idle closes at the limit, and never when off", () => {
  const min = 60_000;
  assert.equal(idleExpired(0, 5 * min - 1, 5), false);
  assert.equal(idleExpired(0, 5 * min, 5), true);
  assert.equal(idleExpired(0, 1e12, 0), false);
});

test("a list of 2,000 chats is walked once per list, and a new list is read afresh", () => {
  const mk = () => Array.from({ length: 2000 }, (_, i) => ({ id: "c" + i, parentChatId: i ? "c" + (i - 1) : null, lockKind: i === 0 ? "password" : null }));
  // Best of several fresh lists: load spikes hit single runs, not the minimum; a per-row walk (quadratic) is far above the limit every time.
  let best = Infinity, big;
  for (let r = 0; r < 7; r++) {
    big = mk();
    const t = performance.now();
    for (const c of big) lockRoot(big, c.id); // a sidebar render: one call per row
    best = Math.min(best, performance.now() - t);
  }
  assert.ok(best < 30, `took ${Math.round(best)} ms`);
  assert.equal(lockRoot(big, "c5"), "c0");
  const unlockedList = big.map((c) => ({ ...c, lockKind: null }));
  assert.equal(lockRoot(unlockedList, "c5"), null, "a changed list is not read from the old one's map");
});

test("on a phone with no app password, Lock chat says it is set at the computer and offers only the chat's own", async () => {
  const { readFileSync } = await import("node:fs");
  const s = readFileSync(new URL("../src/components/Chat/LockGate.tsx", import.meta.url), "utf8");
  assert.match(s, /const atComputer = !appPasswordSet && isRemote\(\);/);
  assert.match(s, /const mode = atComputer \? "chat" : /);
  assert.match(s, /\{atComputer \? \([\s\S]{0,120}lock-at-computer/);
});
