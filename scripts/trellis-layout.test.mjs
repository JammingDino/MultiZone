// The main column's layout survives the trip through Trellis's document
// (0.21.0): the store's rules and Trellis's drawing describe the same tiles.

import test from "node:test";
import assert from "node:assert/strict";
import { allGroups, chatTab, closeTab, focusGroup, initialLayout, navigate, openTab, parseLayout, stillFull, studySetTab } from "../src/lib/tabLayout.ts";
import { dropZone, evenPanels, focusAfter, fromDocument, kindOf, nearDivider, onScreen, paneMinimums, resizePanel, tabBarMetrics, toDocument } from "../src/lib/trellisLayout.ts";
import { layoutRects } from "@danfessler/trellis";

const A = chatTab("a"), B = chatTab("b");

test("tabs map to their kinds", () => {
  assert.equal(kindOf(A), "chat");
  assert.equal(kindOf("@home"), "home");
  assert.equal(kindOf(studySetTab("s")), "study");
  assert.equal(kindOf("C:/x/report.md"), "file");
  assert.equal(kindOf("@settings"), "settings");
});

test("a split layout with a floating window round-trips", () => {
  let l = openTab(navigate(navigate(initialLayout(), A), B, "right"), "C:/x/y.md");
  l = { ...l, floating: [{ group: { kind: "group", id: "w", tabs: ["/z"], active: "/z" }, rect: { x: 0.1, y: 0.1, w: 0.3, h: 0.3 }, z: 2, layer: "overlay" }] };
  const doc = toDocument(l);
  assert.equal(doc.root.kind, "split");
  assert.equal(doc.root.axis, "x");
  assert.deepEqual(Object.keys(doc.views).sort(), [A, B, "/z", "C:/x/y.md"].sort());
  assert.deepEqual(fromDocument(doc, l.focused), l);
});

test("nothing open is an empty document, and comes back as the home screen's group", () => {
  const doc = toDocument(initialLayout());
  assert.equal(doc.root, null);
  const back = fromDocument(doc, "gone");
  assert.equal(back.root.kind, "group");
  assert.deepEqual(back.root.tabs, []);
  assert.equal(back.focused, back.root.id);
});

test("a hidden panel comes back as a window, not lost", () => {
  const doc = toDocument(navigate(initialLayout(), A));
  doc.hidden = [{ panel: { kind: "panel", id: "h", views: [B], selected: B }, restore: { kind: "tab", panel: doc.root.id } }];
  doc.views[B] = { type: "chat" };
  const l = fromDocument(doc, "h");
  assert.deepEqual(l.floating[0].group.tabs, [B]);
  assert.equal(l.focused, "h");
});

test("a floated window is kept wholly inside the tiles", () => {
  const doc = toDocument(navigate(initialLayout(), A));
  doc.floating = [{ panel: { kind: "panel", id: "f", views: [B], selected: B }, rect: { x: 0.75, y: -0.1, w: 0.3, h: 0.5 }, z: 1, layer: "overlay" }];
  doc.views[B] = { type: "chat" };
  const r = fromDocument(doc, "f").floating[0].rect;
  assert.deepEqual(round([r.x, r.y, r.w, r.h]), [0.7, 0, 0.3, 0.5], "moved in from the right and the top, size kept");
  assert.deepEqual(onScreen({ x: -1, y: 0.5, w: 1.4, h: 2 }), { x: 0, y: 0, w: 1, h: 1 }, "bigger than the tiles: shrunk to fit");
  assert.deepEqual(onScreen({ x: 0.1, y: 0.2, w: 0.3, h: 0.3 }), { x: 0.1, y: 0.2, w: 0.3, h: 0.3 });
});

const p = (id, views) => ({ kind: "panel", id, views, selected: views[0] });
const round = (w) => w.map((x) => Math.round(x * 1000) / 1000);
// The sidebar | a column of two chats | the workspace sections.
const tiles = () => ({
  kind: "split", id: "row", axis: "x", weights: [0.2, 0.5, 0.3],
  children: [p("side", ["@sidebar"]), { kind: "split", id: "col", axis: "y", weights: [0.5, 0.5], children: [p("a", [A]), p("b", [B])] }, p("ws", ["@ws:files"])],
});

test("a pane grows along the row it is in, its siblings giving in proportion", () => {
  const r = resizePanel(tiles(), "a", 0.1);
  assert.deepEqual(round(r.weights), [0.2, 0.6, 0.2]);
  assert.deepEqual(r.children[1].weights, [0.5, 0.5]);
  assert.deepEqual(round(resizePanel(tiles(), "side", -0.05).weights), [0.15, 0.55, 0.3]);
});

test("a pane in no row resizes in its column, and stops at the minimum", () => {
  const col = tiles().children[1];
  assert.deepEqual(round(resizePanel(col, "b", 0.1).weights), [0.4, 0.6]);
  assert.deepEqual(round(resizePanel(col, "b", 5).weights), [0.1, 0.9]);
  const full = resizePanel(col, "b", 5);
  assert.equal(resizePanel(full, "b", 0.1), full);
  assert.equal(resizePanel(col, "nope", 0.1), col);
  assert.equal(resizePanel(p("a", [A]), "a", 0.1).kind, "panel");
});

test("evening out shares the room between chats and files, not the sidebar or the sections", () => {
  const t = tiles();
  t.children[1].weights = [0.8, 0.2];
  t.weights = [0.2, 0.3, 0.5];
  const e = evenPanels(t);
  assert.deepEqual(round(e.weights), [0.2, 0.3, 0.5]);
  assert.deepEqual(round(e.children[1].weights), [0.5, 0.5]);
  const two = { kind: "split", id: "r", axis: "x", weights: [0.2, 0.6, 0.2], children: [p("side", ["@sidebar"]), p("a", [A]), p("b", [B])] };
  assert.deepEqual(round(evenPanels(two).weights), [0.2, 0.4, 0.4]);
  assert.equal(evenPanels(null), null);
});

test("a crowded strip lists the tabs it cuts off, at either end, and none that fit", async () => {
  const { clippedTabs } = await import("../src/lib/trellisLayout.ts");
  const strip = { left: 100, right: 400 };
  const tab = (left, width) => ({ left, right: left + width });
  assert.deepEqual(clippedTabs(strip, [tab(100, 100), tab(200, 100), tab(300, 100)]), []);
  assert.deepEqual(clippedTabs(strip, [tab(100, 100), tab(200, 100), tab(300, 100), tab(400, 100)]), [3]);
  assert.deepEqual(clippedTabs(strip, [tab(20, 100), tab(120, 100), tab(220, 100), tab(320, 100)]), [0, 3]);
  assert.deepEqual(clippedTabs(strip, [tab(99.7, 100), tab(300, 100.4)]), [], "subpixel slack");
});

test("picking, opening or closing a tab moves no pane; a split, a resize or a window does", async () => {
  const { samePanes } = await import("../src/lib/trellisLayout.ts");
  const one = navigate(initialLayout(), A);
  const id = one.root.id, with_ = (root) => ({ ...one, root: { ...one.root, ...root } });
  assert.ok(samePanes(one, with_({ tabs: [A, B], active: B })));
  assert.ok(samePanes(one, { ...one, focused: "elsewhere" }));
  const two = navigate(one, B, "right");
  assert.ok(!samePanes(one, two));
  assert.ok(!samePanes(two, { ...two, root: { ...two.root, sizes: [0.7, 0.3] } }));
  assert.ok(!samePanes(one, { ...one, floating: [{ group: { kind: "group", id: "f", tabs: [B], active: B }, rect: { x: 0, y: 0, w: 0.5, h: 0.5 }, z: 1, layer: "stage" }] }), id);
});

// Panes feel (20 Dec): the smallest pane, where a drop lands, which divider a finger grabs.
test("the smallest pane grows with the interface size, and a bad size reads as 100%", () => {
  assert.deepEqual(paneMinimums(16), { w: 180, h: 120 });
  assert.deepEqual(paneMinimums(20), { w: 225, h: 150 });
  assert.deepEqual(paneMinimums(12), { w: 135, h: 90 });
  assert.deepEqual(paneMinimums(NaN), paneMinimums(16));
  assert.deepEqual(paneMinimums(0), paneMinimums(16));
});

test("the tab bar is Trellis's at 100%, grows only by its text with the interface size, and is a whole touch target under a finger", () => {
  assert.deepEqual(tabBarMetrics(16, false), { bar: 34, font: 12, tabMax: 220 });
  assert.deepEqual(tabBarMetrics(20, false), { bar: 37, font: 15, tabMax: 275 });
  assert.deepEqual(tabBarMetrics(24, false), { bar: 40, font: 18, tabMax: 330 });
  assert.deepEqual(tabBarMetrics(16, true), { bar: 44, font: 12, tabMax: 220 });
  assert.deepEqual(tabBarMetrics(20, true), { bar: 44, font: 15, tabMax: 275 });
  assert.deepEqual(tabBarMetrics(NaN, false), tabBarMetrics(16, false));
});

test("Trellis keeps every pane at the minimum, and splits keep their ratio at any window size", () => {
  const root = { kind: "split", id: "s", axis: "x", weights: [0.02, 0.6, 0.38], children: ["a", "b", "c"].map((id) => ({ kind: "panel", id, views: [id], selected: id })) };
  const min = paneMinimums(16);
  for (const width of [1067, 1600, 3840]) {
    const rects = layoutRects(root, { width, height: 700, min: (n, axis) => (axis === "x" ? min.w : 34 + min.h) + 2 });
    const px = (id) => rects.get(id).rect.w * width;
    assert.ok(px("a") >= min.w, `${width}: the 2% pane is held at ${min.w} px, not ${px("a")}`);
    // The others share what is left in their own ratio.
    assert.ok(Math.abs(px("b") / px("c") - 0.6 / 0.38) < 0.01, `${width}: ${px("b")} / ${px("c")}`);
  }
});

test("a drop near a pane's side splits it, the middle joins it, the nearer side wins in a corner", () => {
  const r = { left: 100, top: 50, width: 400, height: 200 };
  assert.equal(dropZone(r, 300, 150), "center");
  assert.equal(dropZone(r, 110, 150), "left");
  assert.equal(dropZone(r, 490, 150), "right");
  assert.equal(dropZone(r, 300, 55), "top");
  assert.equal(dropZone(r, 300, 245), "bottom");
  assert.equal(dropZone(r, 105, 52), "top", "2 px from the top beats 5 px from the left");
  assert.equal(dropZone(r, 100 + 400 * 0.31, 150), "center", "just past 30% is the middle");
});

test("a finger grabs the nearest divider within reach, along its length only", () => {
  const v = { axis: "x", left: 196, top: 0, width: 8, height: 600, id: "v" };
  const h = { axis: "y", left: 204, top: 296, width: 500, height: 8, id: "h" };
  assert.equal(nearDivider([v, h], 210, 100, 14)?.id, "v", "10 px off the line");
  assert.equal(nearDivider([v, h], 230, 100, 14), null, "30 px off is the pane");
  assert.equal(nearDivider([v, h], 400, 310, 14)?.id, "h");
  assert.equal(nearDivider([v, h], 210, 302, 14)?.id, "h", "where they meet, the closer one");
  assert.equal(nearDivider([v], 205, 700, 14), null, "past the divider's end");
});

test("a tab dragged to a pane of its own is in front there; one not in front, or a side pane's, changes nothing (T335)", () => {
  const g = (id, ...tabs) => ({ kind: "group", id, tabs, active: tabs[0] });
  const was = { root: g("a", "one", "two"), focused: "a" };
  const now = { root: { kind: "split", id: "s", dir: "row", sizes: [0.5, 0.5], children: [g("a", "one"), g("b", "two")] }, focused: "a" };
  assert.equal(focusAfter(was, toDocument(now), "two"), "b");
  assert.equal(focusAfter(was, toDocument(now), "one"), "a");
  assert.equal(focusAfter(was, toDocument(now), null), "a");
  assert.equal(focusAfter({ ...now, focused: "a" }, toDocument(now), "two"), "a", "a change of the app's own keeps its own pane in front");
});

test("the maximized pane is part of the layout, and goes only when another pane is what was opened", () => {
  const two = navigate(navigate(initialLayout(), A), B, "right"), [a, b] = allGroups(two).map((g) => g.id);
  const l = { ...two, full: b };
  assert.deepEqual(toDocument(l).navigation, { frame: [b] });
  assert.deepEqual(fromDocument(toDocument(l), l.focused), l);
  assert.equal(parseLayout(JSON.parse(JSON.stringify(l))).full, b, "read back at the next start");
  assert.equal(parseLayout({ ...l, full: "gone" }).full, undefined);
  assert.equal(stillFull(l, focusGroup(l, a)), undefined);
  const side = { ...openTab(focusGroup(two, a), "/x"), full: b };
  assert.equal(stillFull(side, closeTab(side, A)), b, "a tab closed behind it");
  assert.equal(stillFull(side, openTab(side, A)), undefined, "one picked there");
  assert.equal(stillFull(l, openTab(l, "/x")), b);
  assert.equal(stillFull(l, openTab(focusGroup(l, a), "/x")), undefined);
  assert.equal(stillFull(l, closeTab(l, B)), undefined);
  assert.equal(stillFull(l, { ...l, full: "" }), undefined);
  assert.equal(stillFull(l, { ...l, full: a }), a);
});
