import test from "node:test";
import assert from "node:assert/strict";
import { firstView, leftFar, placesOf, placeView, wholeCards } from "../src/lib/boardPlaces.ts";
import { fitClear } from "../src/lib/board.ts";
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

test("where a board opens: readable on a phone, a few things large, never lost far out", () => {
  const bars = { l: 0, t: 8, r: 0, b: 80 }, none = { l: 0, t: 0, r: 0, b: 0 }, note = (x, y = 0) => ({ t: "note", id: `${x}`, x, y, w: 220, h: 130, s: "", bg: "#fff" });
  const strip = [note(0), note(340), note(680)], v = firstView(strip, 390, 750, bars, 1, true).v;
  assert.equal(v.z, 0.65, "a wide drawing opens at reading size"); assert.equal(v.x, 24, "from its left");
  assert.equal(firstView(strip, 390, 750, bars).fit, 1, "all of it in a narrow pane on a computer");
  assert.equal(firstView([note(0), note(100, 800), note(700, 1500)], 390, 750, bars, 1, true).fit, 1, "a tall drawing is all there already");
  assert.ok(firstView([note(0), note(340, 900)], 390, 750, bars, 1, true).fit, "one that would not fit in height either stays whole");
  assert.deepEqual(firstView([c(0, 0), c(600, 0)], 390, 750, bars, 1, true).v, placeView(placesOf([c(0, 0)])[0], 390, 750, bars), "a phone starts at the first card");
  assert.equal(firstView([c(0, 0)], 2460, 1900, none, 1.3).v.z, 1.5 * 1.3, "one card on a big screen has more room");
  assert.equal(firstView([c(0, 0), note(500)], 2460, 1900, none, 1.3).v.z, 1.3, "a drawing is never blown up");
  assert.ok(leftFar({ x: 0, y: 0, z: 0.2 }, [c(0, 0)], 860, 900, none) && !leftFar({ x: 0, y: 0, z: 0.6 }, [c(0, 0)], 860, 900, none) && !leftFar({ x: 0, y: 0, z: 0.2 }, [c(0, 0), c(4000, 0)], 860, 900, none));
  assert.equal(leftFar({ x: 0, y: 0, z: 0.01 }, [], 860, 900, none), false, "an empty board is left as it was");
});

test("a jump leaves its card whole, and the cards round it whole or out of sight", () => {
  const cards = [0, 1, 2, 3].flatMap((x) => [0, 1, 2].map((y) => ({ x: x * 480, y: y * 360, w: 440, h: 320 })));
  const W = 1000, H = 760, bars = { l: 0, t: 8, r: 0, b: 80 }, on = (v, b) => [v.x + b.x * v.z, v.y + b.y * v.z, v.x + (b.x + b.w) * v.z, v.y + (b.y + b.h) * v.z];
  const cut = (v) => cards.filter((b) => { const [x, y, X, Y] = on(v, b); return X > 0 && Y > 0 && x < W && y < H && (x < 0 || y < 0 || X > W || Y > H); }).length;
  const it = cards[4], to = fitClear([{ t: "chat", ...it }], W, H, bars, 20, 1), v = wholeCards(to, cards, W, H, bars, it, 0.7), [x, y, X, Y] = on(v, it);
  assert.ok(cut(to) >= 6 && cut(v) === 0, `${cut(to)} cut before, ${cut(v)} after`);
  assert.ok(x >= 12 && y >= 20 && X <= W - 12 && Y <= H - 92 && v.z >= 0.7, "what it goes to is whole and clear of the bars");
  assert.equal(wholeCards(to, [it], W, H, bars, it, 0.5), to, "nothing cut: it lands where it was going");
  const many = Array.from({ length: 900 }, (_, i) => ({ x: (i % 30) * 97, y: Math.floor(i / 30) * 71 + (i % 7) * 3, w: 90, h: 64 })), start = performance.now();
  wholeCards({ x: -900, y: -600, z: 1 }, many, W, H, bars, many[450], 0.5);
  assert.ok(performance.now() - start < 300, "found at once on a board of 900 cards");
});
