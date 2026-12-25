// The parts every page shares (components/common).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (f) => readFileSync(new URL(`../src/components/common/${f}`, import.meta.url), "utf8");

test("a dialog closes on a press outside it, not on a drag that only ends there", () => {
  const src = read("Modal.tsx");
  assert.match(src, /onPointerDown=\{\(e\) => \{ outside\.current = e\.target === e\.currentTarget; \}\}/);
  assert.match(src, /if \(outside\.current && e\.target === e\.currentTarget\) onClose\(\)/);
  assert.doesNotMatch(src, /mz-overlay[^>]*onClick=\{onClose\}/);
});

test("a reminder's card stays until what was pressed on it is saved", () => {
  assert.match(read("ReminderToasts.tsx"), /goneIsDone\(api\.updateReminder\(id, patch\)\)\.then\(\(\) => drop\(id\), reportError\(failed\)\)/);
});

test("the right-click menu says when the clipboard refused", () => {
  assert.match(read("AppContextMenu.tsx"), /reportError\(item === "paste" \?/);
});

test("Help: a heading folds its topic while searching too", () => {
  // "" is "folded by hand": the only match, which opens itself, stays folded too.
  assert.match(read("HelpModal.tsx"), /const isOpen = open === t\.id \|\| \(shown\.length === 1 && open === null\)/);
  assert.match(read("HelpModal.tsx"), /setOpen\(isOpen \? "" : t\.id\)/);
});
