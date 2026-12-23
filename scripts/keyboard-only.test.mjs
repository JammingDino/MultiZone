// Using the app with no mouse: the places where the focus used to fall to the top of the page, and names
// a screen reader was not given (T224). Source checks: the behaviour itself was checked in a browser.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const src = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8");

test("editing a message: the box has a name, and closing it hands the focus back", () => {
  const s = src("components/Chat/EditComposer.tsx");
  assert.match(s, /aria-label="Edit message"/);
  assert.match(s, /focusBack\(`\[data-msg=.*\[aria-label="Edit"\]`\)/);
});

test("getting a new answer, or resending, leaves the focus in the composer", () => {
  assert.match(src("components/Message/MessageActions.tsx"), /blur\(\);\s*backToComposer\(chatId\);/);
  assert.match(src("components/Message/Message.tsx"), /backToComposer\(chatId\)/);
});
