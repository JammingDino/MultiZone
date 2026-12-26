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
  // Counted, not timed (a busy or slow Mac changes the time, never the count): a map or a search per row reads ids millions of times.
  let reads = 0;
  const big = Array.from({ length: 2000 }, (_, i) => ({ get id() { reads++; return "c" + i; }, parentChatId: i ? "c" + (i - 1) : null, lockKind: i === 0 ? "password" : null }));
  for (let i = 0; i < 2000; i++) lockRoot(big, "c" + i); // a sidebar render: one call per row
  assert.ok(reads >= 2000 && reads <= 2 * 2000, `ids read ${reads} times`);
  assert.equal(lockRoot(big, "c5"), "c0");
  const unlockedList = big.map((c) => ({ ...c, lockKind: null }));
  assert.equal(lockRoot(unlockedList, "c5"), null, "a changed list is not read from the old one's map");
});

test("on a phone or in a browser, Lock chat offers no password of its own (the lock route refuses one), and says where the app's is set", async () => {
  const { readFileSync } = await import("node:fs");
  const s = readFileSync(new URL("../src/components/Chat/LockGate.tsx", import.meta.url), "utf8");
  assert.match(s, /const remote = isRemote\(\), atComputer = !appPasswordSet && remote;/);
  assert.match(s, /const making = !remote && /);
  assert.match(s, /const ready = making \? [^;]+ : !atComputer;/);
  assert.match(s, /\{atComputer \? \([\s\S]{0,120}lock-at-computer/);
});
