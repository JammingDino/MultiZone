// The room line in a board's page bar (src/lib/boardRoom.ts): quiet at 80%, full at the limit, none without a limit.
import test from "node:test";
import assert from "node:assert/strict";
import { MB, raiseTo, roomLine, sizeWords, slowSave, triedBytes, isFullError } from "../src/lib/boardRoom.ts";

const at = (mbs, limit = 24) => ({ bytes: Math.round(mbs * MB), limit });

test("nothing is said until 80% of the limit; then the quiet line; at the limit, the full one", () => {
  assert.equal(roomLine(at(19.1), null), null);
  assert.equal(roomLine(at(19.3), null)?.text, "This board is 19 of 24 MB.");
  assert.equal(roomLine(at(24), null)?.full, false, "at the limit it still saves");
  const full = roomLine(at(24), 25 * MB);
  assert.equal(full?.text, "This board is full (24 MB). Raise to 48 MB or move some to another board.");
  assert.equal(full?.raise, 48);
});

test("no limit, no line; a raise goes to the step that holds the board", () => {
  assert.equal(roomLine(at(500, 0), null), null);
  assert.equal(raiseTo(24, 30 * MB), 48);
  assert.equal(raiseTo(48, 60 * MB), 96);
  assert.equal(raiseTo(800, 801 * MB), 0);
  assert.equal(raiseTo(24, 100 * MB), 200, "a board far over skips the steps it would still not fit");
});

test("the refused save's size is read from the error, and slow needs two saves over 100 ms", () => {
  const e = "this board is full: its items are 25.3 MB and a board holds 24 MB; raise the limit";
  assert.equal(isFullError(e), true);
  assert.equal(triedBytes(e), Math.round(25.3 * MB));
  assert.equal(slowSave([300]), false);
  assert.equal(slowSave([50, 300, 400]), true);
  assert.equal(slowSave([50, 60, 400]), false);
});

test("board info names what takes the room", () => {
  assert.equal(sizeWords({ bytes: 24 * MB, limit: 24, pictures: 18 * MB, ink: 5 * MB, recordings: MB }), "Pictures 18 MB, ink 5 MB, recordings 1 MB");
  assert.equal(sizeWords({ bytes: 2, limit: 24, pictures: 0, ink: 2, recordings: 0 }), "ink under 0.1 MB");
});
