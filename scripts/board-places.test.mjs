import test from "node:test";
import assert from "node:assert/strict";
import { openingView, placesOf, placeView } from "../src/lib/boardPlaces.ts";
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
