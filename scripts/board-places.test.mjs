import test from "node:test";
import assert from "node:assert/strict";
import { placesOf, placeView } from "../src/lib/boardPlaces.ts";
import { emptyFills } from "../src/components/Board/emptyFills.ts";

const c = (x, y, w = 440, h = 320) => ({ t: "chat", chat: `${x},${y}`, x, y, w, h });

test("places read in rows from the top, each left to right; drawings and frames are skipped", () => {
  const items = [c(528, 1084), { t: "frame", x: 0, y: 0, w: 9, h: 9 }, c(64, 1090), c(64, 1428), { t: "note", x: 0, y: 0, w: 5, h: 5, s: "", bg: "#fff", id: "n" }];
  assert.deepEqual(placesOf(items).map((p) => p.item.chat), ["64,1090", "528,1084", "64,1428"]);
});

test("a place is fitted to the free part of the screen, at most 120%", () => {
  const v = placeView(placesOf([c(0, 0)])[0], 390, 700, 100, 200);
  assert.ok(v.z <= 1.2 && v.z > 0.7);
  assert.ok(v.y >= 100 && v.y + 320 * v.z <= 700 - 200 + 1);
});

test("an automation is shown at 100% from its start", () => {
  const v = placeView(placesOf([{ t: "auto", trigger: "t", x: 100, y: 50, w: 780, h: 440 }])[0], 390, 700, 100, 200);
  assert.deepEqual(v, { x: -88, y: 62, z: 1 });
});

test("an empty self-filling frame is found; one with a chat in it, or an ordinary frame, is not", () => {
  const f = (x, fill) => ({ t: "frame", x, y: 0, w: 500, h: 400, ...(fill && { fill }) });
  assert.deepEqual(emptyFills([f(0, { by: "running" }), f(1000, { by: "running" }), f(2000), c(1010, 10)]).map((e) => e.x), [0]);
});
