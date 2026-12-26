// Menus by finger (T390).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { keepFocus } from "../src/lib/focusKeep.ts";
import { markFinger } from "../src/lib/keyboard.ts";

test("a menu opened by a finger or pen has finger-tall rows, one opened by a mouse doesn't", () => {
  const listeners = {}, marks = new Set();
  globalThis.addEventListener = (type, f) => { listeners[type] = f; };
  let menu = null;
  globalThis.document = { querySelector: () => menu, documentElement: { toggleAttribute: (name, on) => (on ? marks.add(name) : marks.delete(name)) } };
  keepFocus();
  for (const [pointerType, marked] of [["touch", true], ["mouse", false], ["pen", true]]) {
    listeners.pointerdown({ pointerType });
    assert.equal(marks.has("data-finger"), marked, pointerType);
    let menuMarked; markFinger({ toggleAttribute: (_, on) => { menuMarked = on; } });
    assert.equal(menuMarked, marked, "a menu opened by it");
  }
  // Its rows would shrink under the press, which then landed on another.
  menu = {};
  listeners.pointerdown({ pointerType: "mouse" });
  assert.ok(marks.has("data-finger"), "an open menu keeps its row size");
});

test("the zone library's two lists draw one rename box between them", () => {
  const list = readFileSync(new URL("../src/components/Zones/InstalledZones.tsx", import.meta.url), "utf8");
  // Two boxes took the focus from each other, and the rename finished as it opened.
  assert.match(list, /renamingId === z\.id && actions\.renamingCompact === compact/);
});
