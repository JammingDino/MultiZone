// T383: what is typed straight after opening something by key goes to it, or nowhere; never into the chat behind.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { holdKeys, holdSecondEnter } from "../src/lib/keyboard.ts";

const src = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8");
const press = (page, key, mods = {}) => {
  const e = Object.assign(new Event("keydown", { cancelable: true }), { key, ...mods });
  page.dispatchEvent(e);
  return e.defaultPrevented;
};

test("held keys: letters and Enter stop, shortcuts and Escape pass, and release lets everything through", () => {
  const page = new EventTarget();
  const release = holdKeys(page);
  for (const k of ["z", " ", "Enter", "Backspace"]) assert.equal(press(page, k), true, k);
  assert.equal(press(page, "Escape"), false);
  assert.equal(press(page, "Tab"), false);
  assert.equal(press(page, "k", { metaKey: true }), false);
  release();
  assert.equal(press(page, "z"), false);
});

test("held keys are let go by themselves when what was asked for never comes", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const page = new EventTarget();
  holdKeys(page);
  t.mock.timers.tick(3000);
  assert.equal(press(page, "z"), false);
});

test("held keys are let go by a press somewhere else", () => {
  const page = new EventTarget();
  holdKeys(page);
  page.dispatchEvent(new Event("pointerdown"));
  assert.equal(press(page, "z"), false);
});

test("what opens takes the keys in the same commit, not only a frame later", () => {
  assert.match(src("lib/useDialogFocus.ts"), /useLayoutEffect\(\(\) => \{ if \(active && ref\.current\) take\(ref\.current, true\)/);
  assert.match(src("components/Sidebar/Sidebar.tsx"), /useLayoutEffect\(\(\) => \{[^\n]*\n\s*if \(searchNonce === searchAsked\)/);
});

test("Escape while a dialog is on its way closes it and goes no further, however long that takes", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const page = new EventTarget();
  let closed = 0;
  holdKeys(page, () => closed++);
  t.mock.timers.tick(60_000);
  // Its sign is on screen: what is typed, sent or pasted meanwhile was not meant for the box behind.
  assert.equal(press(page, "z"), true);
  assert.equal(press(page, "Enter", { ctrlKey: true }), true);
  const paste = new Event("beforeinput", { cancelable: true });
  page.dispatchEvent(paste);
  assert.equal(paste.defaultPrevented, true);
  assert.equal(press(page, "Escape"), true);
  assert.equal(closed, 1);
});

test("a second or held Enter does not reach the message box; a real one half a second later does", () => {
  const page = new EventTarget();
  let menu = false;
  holdSecondEnter(page, () => menu);
  let at = 0;
  const enter = (on, after, mods = {}) => {
    page.tagName = on; // the target of an event sent to `page` is the page
    const e = Object.assign(new Event("keydown", { cancelable: true }), { key: "Enter", ...mods });
    Object.defineProperty(e, "timeStamp", { value: (at += after) });
    page.dispatchEvent(e);
    return e.defaultPrevented;
  };
  // Two elements are needed to tell "somewhere else": the box's own slash menu stands for it here.
  menu = true;
  assert.equal(enter("TEXTAREA", 1000), false, "the pick");
  menu = false;
  assert.equal(enter("TEXTAREA", 100), true, "pressed again at once");
  assert.equal(enter("TEXTAREA", 600, { repeat: true }), true, "held down");
  assert.equal(enter("TEXTAREA", 500), false, "half a second later");
  assert.equal(enter("TEXTAREA", 100), false, "twice in the box itself");
  menu = true;
  enter("TEXTAREA", 1000);
  press(page, "a");
  assert.equal(enter("TEXTAREA", 100), false, "something was typed between");
  assert.equal(enter("BUTTON", 1000), false);
  assert.equal(enter("BUTTON", 50), false, "buttons are not held");
});
