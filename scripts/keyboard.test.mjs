import { readFileSync } from "node:fs";
// Keyboard control (0.21): which shortcuts a dialog lets through, and where
// arrows and typing move focus in a group.

import test from "node:test";
import assert from "node:assert/strict";
import { acceleratorOf, acceleratorText, browserKey, holdBrowserKeys, rovingIndex, rovingTab, shortcutFires, typeahead, typeaheadIndex, imeEnter, isModEnter, sendsMessage } from "../src/lib/keyboard.ts";

const none = { settings: false, zones: false, projects: false, palette: false, help: false };

test("with nothing open every shortcut fires", () => {
  for (const a of ["newChat", "toggleSidebar", "openSettings", "prevChat"]) assert.equal(shortcutFires(a, false, none), true);
});

test("an open layer blocks shortcuts that act behind it", () => {
  const open = { ...none, settings: true };
  for (const a of ["newChat", "toggleSidebar", "focusComposer", "nextChat", "openProjects"]) {
    assert.equal(shortcutFires(a, true, open), false, a);
  }
});

test("the palette is the one shortcut that opens over Settings", () => {
  assert.equal(shortcutFires("openCommandPalette", true, { ...none, settings: true }), true);
  assert.equal(shortcutFires("openCommandPalette", true, { ...none, projects: true }), false);
  assert.equal(shortcutFires("openCommandPalette", true, none), false);
});

test("a shortcut still closes the surface it opened", () => {
  assert.equal(shortcutFires("openSettings", true, { ...none, settings: true }), true);
  assert.equal(shortcutFires("openCommandPalette", true, { ...none, palette: true }), true);
  assert.equal(shortcutFires("toggleShortcutsHelp", true, { ...none, help: true }), true);
  assert.equal(shortcutFires("openZoneLibrary", true, { ...none, settings: true }), false);
  // A popover with no surface of its own open blocks them all.
  assert.equal(shortcutFires("openSettings", true, none), false);
});

test("arrows wrap, Home and End jump, other keys do nothing", () => {
  assert.equal(rovingIndex("ArrowDown", 0, 3), 1);
  assert.equal(rovingIndex("ArrowRight", 2, 3), 0);
  assert.equal(rovingIndex("ArrowUp", 0, 3), 2);
  assert.equal(rovingIndex("Home", 2, 3), 0);
  assert.equal(rovingIndex("End", 0, 3), 2);
  assert.equal(rovingIndex("a", 0, 3), null);
  assert.equal(rovingIndex("ArrowDown", 0, 0), null);
});

test("orientation keeps the other axis's arrows free", () => {
  assert.equal(rovingIndex("ArrowLeft", 1, 3, "vertical"), null);
  assert.equal(rovingIndex("ArrowDown", 1, 3, "horizontal"), null);
  assert.equal(rovingIndex("ArrowUp", 1, 3, "vertical"), 0);
});

test("from nothing focused, forward is the first and back the last", () => {
  assert.equal(rovingIndex("ArrowDown", -1, 4), 0);
  assert.equal(rovingIndex("ArrowUp", -1, 4), 3);
});

test("one Tab stop: the chosen item, else the first", () => {
  assert.deepEqual([0, 1, 2].map((i) => rovingTab(i === 1, i, true)), [-1, 0, -1]);
  assert.deepEqual([0, 1, 2].map((i) => rovingTab(false, i, false)), [0, -1, -1]);
});

test("typing jumps to the next item starting with it", () => {
  const labels = ["Quick chat", "Smart chat", "Coder", "Claude", "Scribe"];
  assert.equal(typeaheadIndex(labels, -1, "c"), 2);
  assert.equal(typeaheadIndex(labels, 2, "c"), 3);
  assert.equal(typeaheadIndex(labels, 3, "c"), 2, "wraps");
  assert.equal(typeaheadIndex(labels, 2, "cl"), 3, "a longer query refines");
  assert.equal(typeaheadIndex(labels, 3, "cl"), 3, "and keeps a match it already has");
  assert.equal(typeaheadIndex(labels, 1, "ss"), 4, "a repeated letter steps on");
  assert.equal(typeaheadIndex(labels, 0, "z"), -1);
});

test("the letters that opened a sub-menu are not the start of a word in it", () => {
  const menu = (...labels) => labels.map((textContent) => ({ textContent })), main = menu("Paste here", "Add here…"), sub = menu("← Board", "Shape", "Sticky note");
  assert.equal(typeahead({ key: "a", timeStamp: 1000 }, main, -1), 1);
  assert.equal(typeahead({ key: "s", timeStamp: 1300 }, sub, -1), 1);
  assert.equal(typeahead({ key: "t", timeStamp: 1400 }, sub, 1), 2, "while its own go on making one");
});

test("a recorded quick-assistant shortcut is an accelerator the backend parses", () => {
  const k = (key, code, m = {}) => ({ key, code, altKey: false, ctrlKey: false, shiftKey: false, metaKey: false, ...m });
  assert.equal(acceleratorOf(k(" ", "Space", { altKey: true }), true), "Alt+Space");
  assert.equal(acceleratorOf(k("K", "KeyK", { metaKey: true, shiftKey: true }), true), "Shift+Cmd+K");
  assert.equal(acceleratorOf(k("1", "Digit1", { ctrlKey: true }), false), "Ctrl+1");
  assert.equal(acceleratorOf(k("k", "KeyK", { metaKey: true }), false), "Super+K");
  // A bare modifier is still being pressed; a bare key would take that key from every app.
  assert.equal(acceleratorOf(k("Alt", "AltLeft", { altKey: true }), true), null);
  assert.equal(acceleratorOf(k("k", "KeyK"), true), null);
});

test("the Enter that ends an IME composition is the input method's, not the app's (sweep 9)", () => {
  assert.ok(imeEnter({ key: "Enter", isComposing: true, keyCode: 13 }));
  assert.ok(imeEnter({ key: "Enter", isComposing: false, keyCode: 229 }), "Safari, just after the composition ends");
  assert.ok(!imeEnter({ key: "Enter", isComposing: false, keyCode: 13 }), "a plain Enter still sends");
  assert.ok(!imeEnter({ key: "a", isComposing: true }), "typing during a composition is not touched");
});

test("Ctrl+Enter or Cmd+Enter is a box's own; with Shift it is the pane's", () => {
  const k = (o) => isModEnter({ key: "Enter", ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, ...o });
  assert.deepEqual([k({ ctrlKey: true }), k({ metaKey: true }), k({}), k({ ctrlKey: true, shiftKey: true }), k({ ctrlKey: true, key: "a" })], [true, true, false, false, false]);
});

test("a letter typed with the focus still on a board's row or tab goes to the board", () => {
  const src = readFileSync(new URL("../src/lib/useGlobalShortcuts.ts", import.meta.url), "utf8");
  assert.match(src, /board\.focus\(\{ preventScroll: true \}\);\s*board\.dispatchEvent\(new KeyboardEvent\("keydown", e\)\)/);
});

test("a dismissed stop notice is remembered past a reload, in the synced ui row", () => {
  const src = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8");
  assert.match(src("lib/uiState.ts"), /"putAwayNotes"/);
  assert.match(src("store/app.ts"), /!putAwayNotes\(\)\.includes\(noteKey\)/);
  assert.match(src("store/app.ts"), /setUi\("putAwayNotes"/);
});

test("Enter sends at a computer and makes a line on an on-screen keyboard; the Ctrl+Enter setting holds on both", () => {
  const key = (o = {}) => ({ key: "Enter", shiftKey: false, ctrlKey: false, metaKey: false, ...o });
  for (const [o, sendKey, onScreen, sends] of [
    [{}, "enter", false, true], [{ shiftKey: true }, "enter", false, false], [{ ctrlKey: true }, "enter", false, true],
    [{}, "enter", true, false], [{ ctrlKey: true }, "enter", true, true],
    [{}, "ctrl_enter", false, false], [{ metaKey: true }, "ctrl_enter", false, true], [{}, "ctrl_enter", true, false], [{ ctrlKey: true }, "ctrl_enter", true, true],
    [{ key: "a", ctrlKey: true }, "enter", true, false],
  ]) assert.equal(sendsMessage(key(o), sendKey, onScreen), sends, JSON.stringify([o, sendKey, onScreen]));
});

test("the keys Edge would answer are known, and typing and the app's other keys are not among them", () => {
  const k = (key, mods = {}) => browserKey({ key, ctrlKey: false, altKey: false, ...mods });
  for (const key of ["F3", "F5", "F7"]) assert.ok(k(key) && k(key, { ctrlKey: true }), key);
  for (const key of ["f", "g", "p", "r", "R"]) assert.ok(k(key, { ctrlKey: true }), key);
  for (const key of ["f", "r", "F2", "F6", "F10", "Enter"]) assert.ok(!k(key), key);
  for (const key of ["c", "v", "x", "z", "a", "Control", "Enter"]) assert.ok(!k(key, { ctrlKey: true }), key);
  assert.ok(!k("r", { ctrlKey: true, altKey: true }));
});

test("a browser's key is held after all of the app has had it, also when a box stops it on its way", () => {
  const press = (key, listen, ctrlKey = true) => {
    const page = new EventTarget(), e = Object.assign(new Event("keydown", { cancelable: true }), { key, ctrlKey, altKey: false });
    holdBrowserKeys(page);
    const seen = [];
    page.addEventListener("keydown", (ev) => { seen.push(ev.defaultPrevented); listen?.(ev); });
    page.dispatchEvent(e);
    const next = Object.assign(new Event("keydown", { cancelable: true }), { key: "a", ctrlKey: false, altKey: false });
    page.dispatchEvent(next); // nothing stays behind for the next key
    return [seen[0], e.defaultPrevented, next.defaultPrevented];
  };
  assert.deepEqual(press("f"), [false, true, false], "a listener added later still finds it free");
  assert.deepEqual(press("F5", (e) => e.stopPropagation(), false), [false, true, false]);
  assert.deepEqual(press("F5", (e) => e.stopImmediatePropagation(), false), [false, true, false]);
  assert.deepEqual(press("c"), [false, false, false]);
});

test("a saved accelerator reads as shortcuts are written elsewhere", () => {
  assert.equal(acceleratorText("CmdOrCtrl+Shift+Space", true), "⌘⇧Space");
  assert.equal(acceleratorText("Ctrl+Alt+Cmd+K", true), "⌃⌥⌘K");
  assert.equal(acceleratorText("CmdOrCtrl+Shift+Space", false), "Ctrl+Shift+Space");
});
