// A finger on a laptop that also has a mouse (T391).
import test from "node:test";
import assert from "node:assert/strict";
import { reach, touchLaptop } from "../src/lib/touchLaptop.ts";

test("a small button takes a tap within the 44 px round it, a big one only on itself", () => {
  const box = (w, h) => ({ left: 100, top: 100, right: 100 + w, bottom: 100 + h });
  assert.equal(reach(box(20, 20), 110, 110), 0);
  assert.equal(reach(box(20, 20), 132, 110), 12);
  assert.equal(reach(box(20, 20), 133, 110), null);
  assert.equal(reach(box(200, 44), 150, 145), null);
});

/** A chain of elements, outermost first: `row` holds what a hover shows, `button` is a control, `faint` can't be seen. */
function page(hover) {
  const on = {};
  const el = (is, parentElement) => ({
    is, parentElement, marks: new Set(), childNodes: [], isConnected: true,
    matches: () => false,
    closest(sel) { const want = sel.startsWith(":is(.group") ? "row" : "button"; for (let e = this; e; e = e.parentElement) if (e.is.includes(want)) return e; return null; },
    setAttribute(n) { this.marks.add(n); }, removeAttribute(n) { this.marks.delete(n); },
  });
  Object.assign(globalThis, {
    addEventListener: (t, f) => { on[t] = f; }, removeEventListener: (t) => { delete on[t]; },
    matchMedia: () => ({ matches: hover }), getComputedStyle: (e) => ({ opacity: e.is.includes("faint") ? "0" : "1" }),
    document: { querySelector: () => page.menu ?? null, elementFromPoint: (x, y) => (x || y ? at(x, y) : page.under), createRange: () => ({ selectNodeContents(t) { this.t = t; }, getClientRects() { return this.t.rects; } }) },
    getSelection: () => ({ isCollapsed: !page.chosen }),
  });
  let at = () => null;
  touchLaptop();
  const press = (target, pointerType = "touch") => {
    let stopped = false;
    const e = { target, pointerType, clientX: 0, clientY: 0, isTrusted: true, preventDefault() {}, stopPropagation() { stopped = true; } };
    page.under = target; on.pointerdown(e); on.click(e); return stopped;
  };
  const row = el("row"), text = el("", row), other = el("row"), remove = el("button faint", row);
  return { on, press, row, text, other, remove, el, look: (f) => { at = f; } };
}

test("a tap beside one small button presses it, not on words, over a selection, between two, or once it came up late", () => {
  globalThis.PointerEvent = class { constructor(type, o) { Object.assign(this, { type, ...o }); } }; globalThis.window = globalThis;
  const { on, press, el, look } = page(true), blank = el("blank"), hits = [];
  const button = (name, left, says = "Copy") => Object.assign(el("button"), { textContent: says, getAttribute: () => null, getBoundingClientRect: () => ({ left, top: -10, right: left + 20, bottom: 10, x: left, y: -10, width: 20, height: 20 }), dispatchEvent: () => hits.push(name) });
  const a = button("a", 8), b = button("b", -29);
  const got = (f, before = blank) => { look(f); hits.length = 0; press(before); return hits.join(); };
  assert.equal(got((x) => (x > 6 ? a : null)), "a");
  for (const says of ["Approve my version", "Discard plan", "Send", "Stop the answer"]) assert.equal(got((x) => (x > 6 ? button("c", 8, says) : null)), "", says);
  assert.equal(got((x) => (x > 6 ? a : x < -6 ? b : null)), "", "8 px from one, 9 from the other");
  assert.equal(got((x) => (x > 6 ? a : null), Object.assign(el("words"), { childNodes: [{ nodeType: 3, rects: [{ left: -5, right: 5, top: -5, bottom: 5 }] }] })), "");
  page.chosen = true; assert.equal(got((x) => (x > 6 ? a : null)), ""); page.chosen = false;
  page.menu = {}; assert.equal(got((x) => (x > 6 ? a : null)), "", "it puts the menu away"); page.menu = null;
  const e = { target: blank, pointerType: "touch", clientX: 0, clientY: 0, isTrusted: true, preventDefault() {}, stopPropagation() {} };
  page.under = blank; look(() => null); on.pointerdown(e); look((x) => (x > 6 ? a : null)); hits.length = 0; on.click(e); assert.equal(hits.join(), "");
  on.pointerdown({ ...e, target: a }); on.click(e); assert.equal(hits.join(), "a", "the browser took the press for it, not the click");
});

test("a tap shows what its row shows on a hover, until the next tap or the mouse moves", () => {
  const { on, press, row, text, other } = page(true);
  assert.equal(press(text), false);
  assert.ok(row.marks.has("data-near"));
  press(other);
  assert.ok(!row.marks.has("data-near") && other.marks.has("data-near"));
  on.pointermove({ pointerType: "touch" });
  assert.ok(other.marks.has("data-near"));
  on.pointermove({ pointerType: "mouse" });
  assert.ok(!other.marks.has("data-near"));
});

test("a tap on a button that can't be seen only shows it", () => {
  const { press, row, remove } = page(true);
  assert.equal(press(remove), true);
  assert.ok(row.marks.has("data-near"));
  remove.is = "button"; // shown now
  assert.equal(press(remove), false);
  assert.ok(remove.marks.has("data-tapped"));
});

test("a mouse, and a phone, are left as they were", () => {
  const desk = page(true);
  assert.equal(desk.press(desk.remove, "mouse"), false);
  assert.equal(desk.row.marks.size, 0);
  const phone = page(false);
  assert.equal(phone.press(phone.remove), false);
  assert.equal(phone.row.marks.size, 0);
});
