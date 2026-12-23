import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { patchTrellis } from "./trellis-patch.ts";
import { sideKinds, sideRow, sideRule, widthsAsked, widthsShown, SIDE_DEFAULT } from "../src/lib/sideWidths.ts";
import { parseLayout } from "../src/lib/tabLayout.ts";
import { sameLayout } from "../src/lib/trellisLayout.ts";

// Trellis's own layout as the app gets it: the maths below is what the tiles draw.
const dir = mkdtempSync(join(tmpdir(), "mz-trellis-"));
const file = join(dir, "trellis.mjs");
const src = patchTrellis(readFileSync(new URL("../node_modules/@danfessler/trellis/dist/index.js", import.meta.url), "utf8"));
writeFileSync(file, src.replace(/"@\/lib\/(\w+)"/g, (_, f) => JSON.stringify(new URL(`../src/lib/${f}.ts`, import.meta.url).href)));
const { layoutRects } = await import(file);
rmSync(dir, { recursive: true });

const p = (id, ...views) => ({ kind: "panel", id, views, selected: views[0] });
const row = (weights, ...children) => ({ kind: "split", id: "r" + children.map((c) => c.id).join(""), axis: "x", weights, children });
const col = (...children) => ({ kind: "split", id: "c" + children.map((c) => c.id).join(""), axis: "y", weights: children.map(() => 1), children });
const SIDE = p("side", "@sidebar"), FILES = p("files", "@ws:files", "@ws:plan"), A = p("a", "chat:a"), B = p("b", "chat:b");
const USUAL = row([0.2, 0.54, 0.26], SIDE, A, FILES);

/** Every pane's width in px in a window this wide, as drawn. */
function drawn(root, width, { sides = SIDE_DEFAULT, rem = 16, gap = 2 } = {}) {
  const min = (_, axis) => (axis === "x" ? 180 * (rem / 16) : 154) + gap;
  const at = layoutRects(root, { width, height: 900, min, mzRule: sides && sideRule(sides, rem, gap) });
  return Object.fromEntries([...at].filter(([, e]) => e.node.kind === "panel").map(([id, e]) => [id, Math.round((e.rect.w * width) / e.scale - gap)]));
}

test("the sidebar is as wide in every window that has room, and the workspace gives way before it", () => {
  for (const w of [3840, 1600, 1280, 1000, 800, 768]) assert.equal(drawn(USUAL, w).side, 288, `${w}`);
  assert.deepEqual(drawn(USUAL, 1600), { side: 288, a: 890, files: 416 });
  assert.deepEqual(drawn(USUAL, 1000), { side: 288, a: 477, files: 229 }); // the chat keeps 30 rem
  assert.deepEqual(drawn(USUAL, 1600), drawn(row([0.05, 0.54, 0.26], SIDE, A, FILES), 1600), "its share says nothing");
});

test("with no room left the sidebar goes to 15 rem and no further, and comes back", () => {
  const three = row([0.2, 0.2, 0.2, 0.2, 0.2], SIDE, A, B, p("c", "chat:c"), FILES);
  assert.equal(drawn(three, 1020).side, 288);
  assert.deepEqual(drawn(three, 1000), { side: 270, a: 180, b: 180, c: 180, files: 180 });
  assert.equal(drawn(three, 970).side, 240);
  assert.equal(drawn(three, 800).side, 240, "below that Trellis draws the row smaller");
  assert.equal(drawn(USUAL, 768, { sides: { sidebar: 60, workspace: 26 } }).a, 180, "never over the main pane's smallest");
  assert.equal(drawn(three, 940, { sides: { sidebar: 12, workspace: 26 } }).side, 192, "dragged narrower than 15 rem, it stays there");
});

test("it follows the interface's size, not the window's", () => {
  assert.equal(drawn(USUAL, 1600, { rem: 20 }).side, 360);
  assert.equal(drawn(USUAL, 3840, { rem: 24 }).side, 432);
  assert.equal(drawn(USUAL, 1920, { rem: 24 }).side, 432);
});

test("whatever is opened, closed or moved beside it, it is as wide", () => {
  const n = 1600;
  for (const [what, root] of Object.entries({
    alone: row([0.25, 0.75], SIDE, A),
    split: row([0.2, 0.27, 0.27, 0.26], SIDE, A, B, FILES),
    right: row([0.4, 0.4, 0.2], FILES, A, SIDE),
    middle: row([1, 1, 1], A, SIDE, B),
    "over the files": row([0.2, 0.8], col(SIDE, FILES), A),
    "inside a column": col(row([0.5, 0.5], SIDE, A), B),
    "in a row in a row": row([0.5, 0.5], col(row([0.5, 0.5], SIDE, A), p("t", "@settings")), B),
    "chats floating": row([0.5, 0.5], SIDE, FILES),
  })) assert.equal(drawn(root, n).side, 288, what);
  // In one pane with a chat, or under one, it is part of that pane.
  assert.equal(drawn(row([0.5, 0.5], p("side", "@sidebar", "chat:a"), B), n).side, 798);
  assert.equal(drawn(row([0.5, 0.5], col(SIDE, A), B), n).side, 798);
  assert.equal(drawn(SIDE, n).side, 1598);
});

test("two workspace columns share its width, so splitting it moves nothing else", () => {
  const w = drawn(row([0.2, 0.54, 0.13, 0.13], SIDE, A, FILES, p("term", "@ws:terminals")), 1600);
  assert.deepEqual(w, { side: 288, a: 890, files: 207, term: 207 });
});

test("a workspace dragged into the chats' room stays where it was put", () => {
  // 1000 px, dragged to 400: the share it left the chats is what it gives way to.
  const at = drawn(row([0.29, 0.308, 0.402], SIDE, A, FILES), 1000, { sides: { sidebar: 18, workspace: 25 } });
  assert.ok(Math.abs(at.files - 400) <= 2, JSON.stringify(at));
});

test("without the widths (the old way) every pane keeps its share", () => {
  assert.deepEqual(drawn(USUAL, 1000, { sides: null }), { side: 198, a: 538, files: 258 });
});

test("a row with nothing but chats, or nothing but the sidebar, is Trellis's own", () => {
  const rule = sideRule(SIDE_DEFAULT, 16, 2), no = () => assert.fail();
  assert.equal(sideRow(1000, [1, 1], [180, 180], [A, B], rule, no), null);
  assert.deepEqual(sideKinds([SIDE, FILES]), ["sidebar", null]);
});

const g = (id, ...tabs) => ({ kind: "group", id, tabs, active: tabs[0] });
const layout = (sizes, sides) => ({ focused: "a", root: { kind: "split", id: "r", dir: "row", children: [g("s", "@sidebar"), g("a", "@home"), g("w", "@ws:files")], sizes }, ...(sides && { sides }) });

test("a layout from before keeps what it shows, at least 15 rem, and no more than it showed on a big screen", () => {
  assert.deepEqual(widthsShown(layout([0.2, 0.54, 0.26]), 1600, 16), { sidebar: 20, workspace: 26 });
  assert.equal(widthsShown(layout([0.2, 0.54, 0.26]), 1000, 16).sidebar, 18, "squeezed by the window, not by hand");
  assert.equal(widthsShown(layout([0.15, 0.59, 0.26]), 1000, 16).sidebar, 15);
  assert.equal(widthsShown(layout([0.2, 0.54, 0.26]), 3840, 24).sidebar, 24);
  assert.deepEqual(widthsShown({ focused: "a", root: g("a", "@home") }, 1600, 16), SIDE_DEFAULT);
});

test("over the API: widths, shares, or neither", () => {
  const cur = layout([0.2, 0.54, 0.26], { sidebar: 18, workspace: 26 });
  const ask = (l) => widthsAsked(l, cur, 1600, 16);
  assert.deepEqual(ask(layout([0.2, 0.54, 0.26], { sidebar: 22, workspace: 26 })), { sidebar: 22, workspace: 26 });
  assert.deepEqual(ask(layout([0.3, 0.44, 0.26])), { sidebar: 30, workspace: 26 }, "a new share is a new width");
  assert.deepEqual(ask(layout([0.3, 0.44, 0.26], cur.sides)), { sidebar: 30, workspace: 26 }, "also in what GET returned");
  assert.deepEqual(ask(layout([0.2, 0.54, 0.26])), cur.sides);
  // Put back after the sidebar was closed.
  assert.deepEqual(widthsAsked(cur, { focused: "a", root: g("a", "@home"), sides: { sidebar: 18, workspace: 26 } }, 1000, 16), cur.sides);
});

test("the widths survive the saved layout; nonsense in them does not", () => {
  const back = (sides) => parseLayout(JSON.parse(JSON.stringify(layout([0.2, 0.54, 0.26], sides))));
  assert.deepEqual(back({ sidebar: 21.5, workspace: 30 }).sides, { sidebar: 21.5, workspace: 30 });
  assert.equal(back({ sidebar: "wide" }).sides, undefined);
  assert.equal(back({ sidebar: -3, workspace: 30 }).sides.sidebar, undefined);
  assert.ok(!sameLayout(back({ sidebar: 20 }), back({ sidebar: 21 })));
  assert.ok(sameLayout(back({ sidebar: 20 }), back({ sidebar: 20.001 })));
});
