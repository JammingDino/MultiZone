import test from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { firstView, halfSeen, leaveIn, leftFar, leftIn, openingView, placesOf, placeView, wholeCards } from "../src/lib/boardPlaces.ts";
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

test("on a phone, all of a column that is nearly as big as its first card alone is there at once", () => {
  const bars = { l: 0, t: 8, r: 0, b: 80 }, column = [0, 980, 1960, 2940].map((y) => ({ t: "goal", goal: `${y}`, x: 0, y, w: 2580, h: 900 }));
  assert.equal(firstView(column, 390, 750, bars, 1, true).fit, 1);
  const three = [0, 360, 720].map((y) => ({ t: "goal", goal: `${y}`, x: 0, y, w: 440, h: 320 }));
  assert.equal(firstView(three, 390, 682, bars, 1, true).fit, 1, "three goals, on a phone with a bar above the board");
  assert.ok(firstView(three, 390, 500, bars, 1, true).first, "too small to read all of them: the first");
  assert.deepEqual(firstView([c(0, 0)], 390, 750, bars, 1, true).v, placeView(placesOf([c(0, 0)])[0], 390, 750, bars), "one alone is as wide as the screen lets it be");
  const { v, first } = firstView([c(0, 0), c(480, 0), c(0, 360)], 390, 750, bars, 1, true);
  assert.deepEqual(first, { x: 0, y: 0, w: 440, h: 320 }); assert.ok(v.x >= 12 && v.x + 440 * v.z <= 378.1, "cards beside one another: the first, whole");
});

test("a view left by hand is only for windows about as big as the one it was left in", () => {
  const big = { x: 1, y: 2, z: 1.5, win: [1600, 1067] }, phone = { x: 3, y: 4, z: 0.8, win: [390, 844] };
  const kept = JSON.parse(JSON.stringify(leaveIn(leaveIn(undefined, big), phone)));
  assert.deepEqual(leftIn(kept, [1500, 1000]), big); assert.deepEqual(leftIn(kept, [390, 760]), phone, "a phone's address bar came or went");
  assert.equal(leftIn(kept, [844, 390]), undefined, "the phone on its side"); assert.equal(leftIn(kept, [3840, 2160]), undefined);
  assert.deepEqual(leaveIn(kept, { ...big, z: 2 }), [{ ...big, z: 2 }, phone], "one a size of window");
  assert.deepEqual(leftIn({ x: 1, y: 2, z: 1 }, [390, 844]), { x: 1, y: 2, z: 1 }, "kept by a version that didn't say the window");
  for (const bad of [undefined, null, {}, { x: 1, y: 1, z: 0 }, { x: null, y: 1, z: 1 }, [null]]) assert.equal(leftIn(bad, [390, 844]), undefined);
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

test("a jump lands where it did when every stop was added up card by card (T376)", () => {
  let seed = 7; const r = () => (seed = (seed * 16807) % 2147483647) / 2147483647, spots = [];
  for (let k = 0; k < 400; k++) {
    const W = 300 + Math.floor(r() * 3500), H = 300 + Math.floor(r() * 1900), grid = r() < 0.4, z = [1, 1.2, 0.5, 0.25, r() * 2 + 0.05][Math.floor(r() * 5)];
    const count = 1 + Math.floor(r() ** 3 * 60), cols = 1 + Math.floor(r() * 30), bars = { l: 0, t: r() < 0.5 ? 8 : 50, r: r() < 0.3 ? 68 : 0, b: r() < 0.5 ? 80 : 108 };
    const cards = Array.from({ length: count }, (_, i) => (grid ? { x: (i % cols) * 480, y: Math.floor(i / cols) * 360, w: 440, h: 320 } : { x: (r() - 0.5) * 6000, y: (r() - 0.5) * 4000, w: 20 + r() * 900, h: 20 + r() * 700 }));
    const keep = cards[Math.floor(r() * count)];
    const v = { x: W / 2 - (keep.x + keep.w / 2) * z + (r() < 0.5 ? 0 : (r() - 0.5) * W), y: H / 2 - (keep.y + keep.h / 2) * z + (r() < 0.5 ? 0 : (r() - 0.5) * H), z };
    const to = wholeCards(v, cards, W, H, bars, keep, z * r());
    spots.push([to.x, to.y, to.z].map((n) => n.toFixed(6)).join());
  }
  assert.equal(createHash("sha256").update(spots.join(";")).digest("hex").slice(0, 16), "1edea8c38ae3878d");
});

test("on a laptop, a column of goals opens with the third clear of the bars (T376)", () => {
  const bars = { l: 0, t: 46, r: 0, b: 108 }, goals = [2580, 1220, 1220, 1220, 1900].map((w, i) => ({ t: "goal", goal: `${i}`, x: 40, y: 40 + i * 980, w, h: 900 }));
  const { v, first, column } = firstView(goals, 856, 950, bars), to = wholeCards(column.v, goals, 856, 950, bars, column.first, 0.12);
  assert.ok(halfSeen(wholeCards(v, goals, 856, 950, bars, first, 0.24), goals, 856, 950, bars) > 0, "the first alone leaves one half seen");
  assert.ok(halfSeen(to, goals, 856, 950, bars) <= 1);
  assert.ok(to.y + goals[2].y * to.z >= bars.t && to.y + (goals[2].y + 900) * to.z <= 950 - bars.b);
});

test("a grid of cards opens on a full window, not on its first column pushed aside to save a card from the toolbar (T492)", () => {
  const whole = (u, cards, W, H, { t, b }) => cards.filter((q) => { const x = u.x + q.x * u.z, y = u.y + q.y * u.z; return x >= 0 && y >= t && x + q.w * u.z <= W && y + q.h * u.z <= H - b; }).length;
  for (const [w, h, gx, gy] of [[320, 240, 20, 20], [440, 320, 40, 40]]) for (const [W, H] of [[888, 996], [856, 950], [1200, 900], [1900, 1000]]) for (const b of [0, 73]) {
    const cards = Array.from({ length: 300 }, (_, i) => c((i % 20) * (w + gx), Math.floor(i / 20) * (h + gy), w, h)), bars = { l: 0, t: 46, r: 0, b };
    const { v, first } = firstView(cards, W, H, bars), to = openingView(v, cards, W, H, bars, first, Math.min(v.z, Math.max(300 / w, 220 / h)));
    assert.ok(whole(to, cards, W, H, bars) >= 2 && whole(to, cards, W, H, bars) >= whole(v, cards, W, H, bars), `${W}x${H} bar ${b}: ${whole(to, cards, W, H, bars)} whole`);
  }
  // A narrow pane has room for one column: its neighbour goes out of sight, as in any jump.
  const cards = Array.from({ length: 300 }, (_, i) => c((i % 20) * 340, Math.floor(i / 20) * 260, 320, 240)), bars = { l: 0, t: 88, r: 0, b: 73 }, { v, first } = firstView(cards, 480, 690, bars);
  const to = openingView(v, cards, 480, 690, bars, first);
  assert.ok(v.x + 340 * v.z < 480 && to.x + 340 * to.z >= 480, "no sliver of the second column");
});
