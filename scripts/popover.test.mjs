// Where a floating menu goes, and which press on it counts (src/components/common/Popover.tsx).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import ts from "typescript";

const src = readFileSync(new URL("../src/components/common/Popover.tsx", import.meta.url), "utf8");
const piece = (from, to) => { const i = src.indexOf(from); assert.ok(i >= 0, from); return src.slice(i, src.indexOf(to, i) + to.length); };
const js = ts.transpile([
  ...["const MARGIN", "const OFFSET", "const MIN_HEIGHT", "const AGAIN_MS"].map((c) => piece(c, ";")),
  ...["placeMenu", "pointRect", "openedByIt"].map((f) => piece(`export function ${f}`, "\n}\n")),
].join("\n"), { target: "ES2022", module: "ESNext" });
const { placeMenu, pointRect, openedByIt } = await import("data:text/javascript," + encodeURIComponent(js));

const phone = { width: 390, height: 844 };
const at = (y, height, x = 300) => placeMenu(pointRect(x, y), { width: 200, height }, phone, { side: "bottom", align: "start" });

test("a menu at a point goes under it, or over it where there is more room", () => {
  assert.deepEqual(at(200, 300), { left: 182, top: 204, maxHeight: 300, side: "bottom" });
  assert.deepEqual(at(700, 300), { left: 182, top: 396, maxHeight: 300, side: "top" });
});

test("a menu too tall for either side slides over the point, whole and inside the window", () => {
  for (const y of [300, 422, 500]) {
    const m = at(y, 570);
    assert.equal(m.maxHeight, 570, `every line shows at ${y}`);
    assert.ok(m.top >= 8 && m.top + 570 <= 836, `inside the window at ${y}: ${m.top}`);
    assert.ok(m.top < y && m.top + 570 > y, "over the point");
  }
  assert.equal(at(422, 828).top, 8, "as tall as the window has room for");
  assert.ok(at(422, 829).maxHeight < 829, "taller than the window: it scrolls");
});

test("a menu under a button never slides over it: it scrolls in the room there is", () => {
  const button = { left: 300, top: 450, right: 344, bottom: 494, width: 44, height: 44 };
  const m = placeMenu(button, { width: 200, height: 570 }, phone, { side: "bottom", align: "start" });
  assert.deepEqual([m.side, m.top + m.maxHeight <= button.top || m.top >= button.bottom], ["top", true]);
});

test("the press that opened a menu can't also choose from it", () => {
  const from = { x: 360, y: 485, up: 1000 }, tap = (x, y, detail = 1) => ({ clientX: x, clientY: y, detail });
  assert.ok(openedByIt(tap(360, 485), from, 1001, 1120), "a second tap");
  assert.ok(openedByIt(tap(365, 478, 2), from, 1001, 1300), "a double click, a little off");
  assert.ok(openedByIt(tap(360, 485), { ...from, up: 3000 }, 1500, 3100), "a long press that opened it, let go much later, then a tap");
  assert.ok(!openedByIt(tap(360, 485), from, 1001, 1600), "the same place, later: meant");
  assert.ok(!openedByIt(tap(330, 513), from, 1001, 1100), "the next line down, at once: meant");
  assert.ok(!openedByIt(tap(0, 0, 0), { x: 0, y: 0, up: 1000 }, 1001, 1010), "a key: meant");
});

test("both the menu and the ground behind it ask, so a double tap leaves the menu open", () => {
  assert.equal(src.match(/onClickCapture=\{dropIfOpening\}/g)?.length, 2);
  assert.match(src, /openedByIt\(\{ clientX: press\.x, clientY: press\.y, detail: e\.detail \}, opening\.current\.from, opening\.current\.at, performance\.now\(\)\)\) \{ e\.preventDefault\(\); e\.stopPropagation\(\); \}/);
});

test("a menu opened by key starts on its first line, not on an on/off line that is on", () => {
  assert.match(src, /\[aria-checked='true'\]:not\(\[role='menuitemcheckbox'\]\)/);
});
