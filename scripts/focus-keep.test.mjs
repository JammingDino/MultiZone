// A press that takes its own control away must not drop the keyboard at the top of the page (T264).
import test from "node:test";
import assert from "node:assert/strict";
import { nextFocus } from "../src/lib/focusKeep.ts";

// A page as nested names: a control is a word, a box holds others.
function page(tree, off = []) {
  const kids = {}, all = [];
  const walk = (o, name) => { kids[name] = []; for (const [k, v] of Object.entries(o)) { all.push(k); if (v) { walk(v, k); kids[name].push(...kids[k]); } else kids[name].push(k); } };
  walk(tree, "page");
  const usable = (x) => all.includes(x) && !kids[x] && !off.includes(x);
  return { here: (x) => all.includes(x), usable, inside: (x) => kids[x].filter(usable) };
}
const list = { el: "del2", box: "pane", up: ["row2", "list", "pane"], stops: ["new", "open1", "del1", "open2", "del2", "open3", "del3", "help"] };

test("a deleted row hands the focus to the next one, the last one to the one before", () => {
  const rows = { new: 0, list: { row1: { open1: 0, del1: 0 }, row3: { open3: 0, del3: 0 } }, help: 0 };
  assert.equal(nextFocus([list], page({ pane: rows })), "open3");
  const last = { ...list, el: "del3", up: ["row3", "list", "pane"] };
  assert.equal(nextFocus([last], page({ pane: { new: 0, list: { row1: { open1: 0, del1: 0 }, row2: { open2: 0, del2: 0 } }, help: 0 } })), "del2");
});

test("what took the button's place comes first: Delete turned into No and Yes", () => {
  assert.equal(nextFocus([list], page({ pane: { new: 0, list: { row2: { open2: 0, no: 0, yes: 0 }, row3: { open3: 0, del3: 0 } } } })), "no");
});

test("something new far away is not where the focus goes", () => {
  const s = { ...list, up: ["a", "b", "c", "row2", "list", "pane"] };
  assert.equal(nextFocus([s], page({ pane: { toast: 0, list: { row3: { open3: 0 } } } })), "open3");
});

test("a button that was off while it worked gets the focus back", () => {
  assert.equal(nextFocus([list], page({ pane: { list: { row2: { del2: 0 } } } })), "del2");
});

test("a row archived from its own menu: the menu is gone too, so the row's neighbour", () => {
  const menu = { el: "archive", box: "menu", up: ["menu"], stops: ["rename", "archive"] };
  assert.equal(nextFocus([list, menu], page({ pane: { list: { row1: { open1: 0 }, row3: { open3: 0 } } } })), "open3");
});

test("a row of a list gone through with the arrows, which Tab does not stop at, hands over to the next row", () => {
  const p = page({ pane: { list: { rowA: 0, rowC: 0 }, help: 0 } }), usable = (x, from) => p.usable(x) && (from.startsWith("row") || !x.startsWith("row"));
  const at = { box: "pane", up: ["list", "pane"], stops: ["rowA", "rowB", "rowC", "help"] };
  const all = { ...p, usable, inside: (x, from) => p.inside(x).filter((y) => usable(y, from)) };
  assert.equal(nextFocus([{ ...at, el: "rowB" }], all), "rowC");
  assert.equal(nextFocus([{ ...at, el: "gone", stops: ["rowA", "gone", "rowC", "help"] }], all), "help");
});

test("nothing left nearby: it stays where the browser put it", () => {
  assert.equal(nextFocus([list], page({ other: { x: 0 } })), null);
});
