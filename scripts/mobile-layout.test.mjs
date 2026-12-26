// The phone layout (0.21): when the window is a phone, and which tab it shows.

import test from "node:test";
import assert from "node:assert/strict";
import { cameFrom, dropTaps, isPhone, phonePane, foldedPanels, BOARD_PHONE_QUERY, NARROW_QUERY } from "../src/lib/mobileLayout.ts";
import {
  HOME_TAB, SIDEBAR_TAB, SETTINGS_TAB, DEFAULT_SECTIONS, chatTab, dockPanel, initialLayout, navigate, openTab, sectionTab, activate, groupOf,
} from "../src/lib/tabLayout.ts";

const A = chatTab("a"), B = chatTab("b");

test("phones portrait and landscape, desktops and tablets not", () => {
  for (const w of [360, 390, 412, 430]) assert.equal(isPhone(w, 844, true), true, `${w} portrait`);
  for (const [w, h] of [[844, 390], [932, 430], [640, 360]]) assert.equal(isPhone(w, h, true), true, `${w}x${h} landscape`);
  // A desktop window dragged narrow gets the phone layout; a short one keeps its panes.
  assert.equal(isPhone(700, 900, false), true);
  assert.equal(isPhone(1280, 420, false), false);
  assert.equal(isPhone(768, 1024, true), false);
  assert.equal(isPhone(1024, 768, true), false);
  assert.equal(isPhone(1920, 1080, false), false);
  assert.match(NARROW_QUERY, /max-width: 767px.*max-height: 500px/);
  assert.match(BOARD_PHONE_QUERY, /max-width: 640px.*max-height: 500px\) and \(pointer: coarse/); // a narrow window on a computer keeps the board's tools
});

test("one tab at a time: the focused pane's, panels and Settings left out", () => {
  assert.deepEqual(phonePane(initialLayout()), { tabs: [], active: HOME_TAB });

  let l = navigate(initialLayout(), A);
  l = navigate(l, B, "right");
  l = openTab(l, "/notes.md");
  l = dockPanel(l, [SIDEBAR_TAB], "left", 0.2);
  l = dockPanel(l, DEFAULT_SECTIONS.map(sectionTab), "right", 0.26);
  const p = phonePane(l);
  assert.deepEqual(p.tabs, [A, B, "/notes.md"]);
  assert.equal(p.active, "/notes.md");

  // Picking a tab from the strip focuses its pane; the split stays.
  l = activate(l, groupOf(l, A).id, A);
  assert.equal(phonePane(l).active, A);
  assert.equal(l.root.kind, "split");

  // Focus left on a pane of panels falls back to a pane with content.
  assert.notEqual(phonePane({ ...l, focused: groupOf(l, SIDEBAR_TAB).id }).active, SIDEBAR_TAB);

  // A panel dragged into a chat's pane and in front there: the chat shows.
  const mixed = { root: { kind: "group", id: "g", tabs: [A, SIDEBAR_TAB, SETTINGS_TAB], active: SIDEBAR_TAB }, focused: "g" };
  assert.deepEqual(phonePane(mixed), { tabs: [A], active: A });
});

test("the narrow: variant is the same line as isPhone, one @media block per query", async () => {
  const { readFileSync } = await import("node:fs");
  const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
  const variant = css.slice(css.indexOf("@custom-variant narrow"), css.indexOf("@theme"));
  // A comma list in one @media compiled to its first query only: a phone on its side got no narrow: class.
  assert.doesNotMatch(variant, /@custom-variant narrow \(/);
  const blocks = [...variant.matchAll(/@media ([^{]+)\{\s*@slot;/g)].map((m) => m[1].trim());
  assert.deepEqual(blocks, NARROW_QUERY.split(", "));
});

test("at phone width a docked panel is folded unless its drawer is out; wide, nothing is", () => {
  const both = dockPanel(dockPanel(initialLayout(), [SIDEBAR_TAB], "left", 0.2), DEFAULT_SECTIONS.map(sectionTab), "right", 0.26);
  const none = { sidebarOpen: false, workspaceOpen: false };
  assert.deepEqual(foldedPanels(both, false, none), []);
  assert.deepEqual(foldedPanels(both, true, none), ["sidebar", "workspace"]);
  assert.deepEqual(foldedPanels(both, true, { sidebarOpen: false, workspaceOpen: true }), ["sidebar"]);
  // A panel the layout doesn't hold is closed, not folded.
  assert.deepEqual(foldedPanels(initialLayout(), true, none), []);
});

test("the second tap of a double tap presses nothing under a drawer that just went", async () => {
  const on = new EventTarget();
  let pressed = 0;
  dropTaps(20, on);
  on.addEventListener("click", (e) => { if (!e.defaultPrevented) pressed++; });
  const click = () => on.dispatchEvent(new Event("click", { cancelable: true }));
  click();
  await new Promise((r) => setTimeout(r, 40));
  click();
  assert.equal(pressed, 1);
});

test("back goes through the tabs seen, each once, and a closed one is passed over", () => {
  const C = chatTab("c"), open = [A, B, C];
  let came = cameFrom([], HOME_TAB, A, [A]); // home was replaced by the chat it began
  assert.deepEqual(came, [HOME_TAB]);
  came = cameFrom(came, A, B, open);
  came = cameFrom(came, B, C, open);
  assert.deepEqual(came, [HOME_TAB, A, B]);
  assert.deepEqual(cameFrom(came, C, B, open), [HOME_TAB, A], "the press itself is not a new step");
  assert.deepEqual(cameFrom(came, C, A, open), [HOME_TAB, B, C], "picked from the strip: C is where it came from");
  assert.deepEqual(cameFrom(came, C, B, [A, B]), [HOME_TAB, A]);
  assert.deepEqual(cameFrom([HOME_TAB, A, B], C, HOME_TAB, [B, C, HOME_TAB]), [B, C], "A was closed");
  let to = [A, B]; // to and fro ten times is still one press from leaving
  let list = []; for (let i = 0; i < 10; i++) { list = cameFrom(list, to[0], to[1], open); to = to.reverse(); }
  assert.ok(list.length <= 1);
});
