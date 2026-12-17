// A long thread mounts only its latest turns, grows upward, and never slides under a reader.
import test from "node:test";
import assert from "node:assert/strict";
import { firstTurns, mountStart, slideWhileFollowing, startToReach, THREAD_PAGE } from "../src/lib/threadWindow.ts";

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
  assert.equal(slideWhileFollowing(100, 99, 20, true), 20); // 80 mounted: within two pages
  assert.equal(slideWhileFollowing(101, 100, 20, true), 101 - THREAD_PAGE);
  assert.equal(slideWhileFollowing(500, 499, 20, false), 20); // scrolled up: nothing moves under them
});

test("a window opened down to an old message stays open until a turn arrives", () => {
  // A search jump from the bottom to the first message: the reader still counts as following.
  const total = 140;
  const jumped = startToReach(total - THREAD_PAGE, 0);
  assert.equal(slideWhileFollowing(total, total, jumped, true), jumped);
  assert.equal(slideWhileFollowing(total + 1, total, jumped, true), total + 1 - THREAD_PAGE, "then a new turn while following");
});

test("the first frame fills the window it opens in, and never more than a page", () => {
  const long = Array(100).fill(2000); // 560 px each
  assert.equal(firstTurns(2160, long), 5);
  assert.equal(firstTurns(1067, long), 3);
  assert.equal(firstTurns(300, [40, 40]), 2); // all there is
  assert.equal(firstTurns(2160, Array(100).fill(0)), 37); // 60 px each
  assert.equal(firstTurns(40000, long), THREAD_PAGE);
});
