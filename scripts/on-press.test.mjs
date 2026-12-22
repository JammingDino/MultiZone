// Opening on the press (T203): once per press, never twice, and only for a mouse.
import test from "node:test";
import assert from "node:assert/strict";
import { onPress } from "../src/lib/onPress.ts";

const button = { tagName: "BUTTON" };
button.closest = () => button;
const ev = (over = {}) => ({ pointerType: "mouse", button: 0, detail: 1, target: button, currentTarget: button, stopped: 0, preventDefault() { this.stopped++; }, ...over });
const counted = () => { let n = 0; const h = onPress(() => n++); return { h, n: () => n }; };

test("a mouse press runs it at once, and its click does not run it again", () => {
  const { h, n } = counted();
  h.onPointerDown(ev());
  assert.equal(n(), 1);
  const down = ev();
  h.onMouseDown(down);
  assert.equal(down.stopped, 1); // the focus stays with what opened
  h.onClick(ev());
  assert.equal(n(), 1);
  h.onPointerDown(ev()); h.onClick(ev());
  assert.equal(n(), 2);
});

test("a finger, a pen and the keyboard run it on the click", () => {
  for (const pointerType of ["touch", "pen"]) {
    const { h, n } = counted();
    h.onPointerDown(ev({ pointerType }));
    assert.equal(n(), 0);
    h.onClick(ev());
    assert.equal(n(), 1);
  }
  const { h, n } = counted();
  h.onPointerDown(ev()); // let go somewhere else, so no click came
  h.onClick(ev({ detail: 0 })); // then Enter
  assert.equal(n(), 2);
});

test("the right button, Ctrl and a button inside the row do nothing on the press", () => {
  const { h, n } = counted();
  const row = { tagName: "DIV", closest: () => null };
  h.onPointerDown(ev({ button: 2 }));
  h.onPointerDown(ev({ ctrlKey: true }));
  h.onPointerDown(ev({ currentTarget: row }));
  h.onClick(ev({ currentTarget: row }));
  assert.equal(n(), 0);
  h.onPointerDown(ev({ target: row, currentTarget: row }));
  assert.equal(n(), 1);
});
