// T383: what is typed straight after opening something by key goes to it, or nowhere; never into the chat behind.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { holdKeys } from "../src/lib/keyboard.ts";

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

test("what opens takes the keys in the same commit, not only a frame later", () => {
  assert.match(src("lib/useDialogFocus.ts"), /useLayoutEffect\(\(\) => \{ if \(active && ref\.current\) take\(ref\.current, true\)/);
  assert.match(src("components/Sidebar/Sidebar.tsx"), /useLayoutEffect\(\(\) => \{[^\n]*\n\s*if \(searchNonce === searchAsked\)/);
});
