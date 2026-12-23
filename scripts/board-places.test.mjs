import test from "node:test";
import assert from "node:assert/strict";
import { besideView, firstView, leftFar, openingView, placesOf, placeView } from "../src/lib/boardPlaces.ts";
import { emptyFills } from "../src/components/Board/emptyFills.ts";

const c = (x, y, w = 440, h = 320) => ({ t: "chat", chat: `${x},${y}`, x, y, w, h });

test("places read in rows from the top, each left to right; drawings and frames are skipped", () => {
  const items = [c(528, 1084), { t: "frame", x: 0, y: 0, w: 9, h: 9 }, c(64, 1090), c(64, 1428), { t: "note", x: 0, y: 0, w: 5, h: 5, s: "", bg: "#fff", id: "n" }];
  assert.deepEqual(placesOf(items).map((p) => p.item.chat), ["64,1090", "528,1084", "64,1428"]);
});

test("a place is fitted to the free part of the screen, at most 120%", () => {
  const v = placeView(placesOf([c(0, 0)])[0], 390, 700, { l: 0, t: 100, r: 0, b: 200 });
  assert.ok(v.z <= 1.2 && v.z > 0.7);
  assert.ok(v.y >= 100 && v.y + 320 * v.z <= 700 - 200 + 1);
});

test("an automation is shown whole, clear of the bars", () => {
  const v = placeView(placesOf([{ t: "auto", trigger: "t", x: 100, y: 50, w: 780, h: 440 }])[0], 390, 700, { l: 0, t: 8, r: 0, b: 80 });
  assert.ok(v.x + 100 * v.z >= 11.9 && v.x + 880 * v.z <= 378.1 && v.y + 50 * v.z >= 20 && v.y + 490 * v.z <= 608);
});

test("an empty self-filling frame is found; one with a chat in it, or an ordinary frame, is not", () => {
  const f = (x, fill) => ({ t: "frame", x, y: 0, w: 500, h: 400, ...(fill && { fill }) });
  assert.deepEqual(emptyFills([f(0, { by: "running" }), f(1000, { by: "running" }), f(2000), c(1010, 10)]).map((e) => e.x), [0]);
});

test("a board first opened with the notebook beside it starts readable, not at half size", () => {
  const cards = (n) => Array.from({ length: n }, (_, i) => ({ t: "chat", chat: "c" + i, x: (i % (n / 2)) * 480, y: i < n / 2 ? 0 : 360, w: 440, h: 320 }));
  const bare = { l: 0, t: 60, r: 0, b: 110 }, out = { ...bare, r: 330 }, at = (items, clear) => openingView(items, 860, 900, clear, bare);
  const v = at(cards(6), out);
  assert.equal(v.z, 0.65); assert.equal(v.x, 24, "from its left edge"); assert.ok(v.y >= 84 && v.y + 680 * v.z <= 900 - 110, "clear of the bars");
  assert.equal(at(cards(6), bare), null, "the notebook away: all of it");
  assert.equal(at(cards(2), out), null, "all of it is readable as it is");
  assert.equal(at(cards(30), out), null, "a big board stays an overview");
  assert.equal(at([], out), null);
});

test("the notebook opened over a board that was all in sight: it all moves into what is left", () => {
  const items = [c(0, 0), c(480, 0)], bare = { l: 0, t: 60, r: 0, b: 110 }, out = { ...bare, r: 344 }, v = { z: 0.84, x: 40, y: 200 };
  const to = besideView(items, 860, 900, v, out, bare), right = (u) => 920 * u.z + u.x;
  assert.ok(right(to) <= 860 - 344 && to.x >= 24 - 1e-9 && to.z < v.z, "clear of it");
  const mid = (u) => 160 * u.z + u.y; assert.ok(Math.abs(mid(to) - mid(v)) < 1e-9, "at the height it was");
  assert.equal(besideView([c(0, 0)], 860, 900, v, out, bare), null, "nothing goes under it: nothing moves");
  assert.equal(besideView(items, 860, 900, { z: 1.5, x: 0, y: 0 }, out, bare), null, "in the midst of the board: left alone");
  assert.equal(besideView([c(0, 0), c(1200, 0)], 860, 900, { z: 0.51, x: 10, y: 200 }, out, bare).z, 0.5, "never under half size: from its left");
  assert.equal(besideView([], 860, 900, v, out, bare), null);
});

test("where a board opens: readable on a phone, a few things large, never lost far out", () => {
  const bars = { l: 0, t: 8, r: 0, b: 80 }, none = { l: 0, t: 0, r: 0, b: 0 }, note = (x, y = 0) => ({ t: "note", id: `${x}`, x, y, w: 220, h: 130, s: "", bg: "#fff" });
  const strip = [note(0), note(340), note(680)], v = firstView(strip, 390, 750, bars, bars, 1, true).v;
  assert.equal(v.z, 0.65, "a wide drawing opens at reading size"); assert.equal(v.x, 24, "from its left");
  assert.equal(firstView(strip, 390, 750, bars, bars).fit, 1, "all of it in a narrow pane on a computer");
  assert.equal(firstView([note(0), note(100, 800), note(700, 1500)], 390, 750, bars, bars, 1, true).fit, 1, "a tall drawing is all there already");
  assert.ok(firstView([note(0), note(340, 900)], 390, 750, bars, bars, 1, true).fit, "one that would not fit in height either stays whole");
  assert.deepEqual(firstView([c(0, 0), c(600, 0)], 390, 750, bars, bars, 1, true).v, placeView(placesOf([c(0, 0)])[0], 390, 750, bars), "a phone starts at the first card");
  assert.equal(firstView([c(0, 0)], 2460, 1900, none, none, 1.3).v.z, 1.5 * 1.3, "one card on a big screen has more room");
  assert.equal(firstView([c(0, 0), note(500)], 2460, 1900, none, none, 1.3).v.z, 1.3, "a drawing is never blown up");
  assert.ok(leftFar({ x: 0, y: 0, z: 0.2 }, [c(0, 0)], 860, 900, none) && !leftFar({ x: 0, y: 0, z: 0.6 }, [c(0, 0)], 860, 900, none) && !leftFar({ x: 0, y: 0, z: 0.2 }, [c(0, 0), c(4000, 0)], 860, 900, none));
  assert.equal(leftFar({ x: 0, y: 0, z: 0.01 }, [], 860, 900, none), false, "an empty board is left as it was");
});
