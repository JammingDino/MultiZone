// A long thread mounts only its latest turns, grows upward, and never slides under a reader.
import test from "node:test";
import assert from "node:assert/strict";
import { mountStart, slideWhileFollowing, startToReach, THREAD_PAGE } from "../src/lib/threadWindow.ts";

test("a short chat mounts everything; a long one only its last page", () => {
  assert.equal(mountStart(10, null), 0);
  assert.equal(mountStart(500, null), 500 - THREAD_PAGE);
});

test("new turns extend a frozen window instead of sliding it", () => {
  const first = mountStart(500, null);
  assert.equal(mountStart(520, first), first);
});

test("a thread that shrank below the frozen start still mounts a page", () => {
  assert.equal(mountStart(100, 300), 100 - THREAD_PAGE);
});

test("a jump to an unmounted turn opens the window down to it, with context", () => {
  assert.equal(startToReach(460, 100), 95);
  assert.equal(startToReach(460, 2), 0);
  assert.equal(startToReach(460, 470), 460);
});

test("a reader following the latest turn lets go of the oldest, a page at a time", () => {
  assert.equal(slideWhileFollowing(100, 20, true), 20); // 80 mounted: within two pages
  assert.equal(slideWhileFollowing(101, 20, true), 101 - THREAD_PAGE);
  assert.equal(slideWhileFollowing(500, 20, false), 20); // scrolled up: nothing moves under them
});
