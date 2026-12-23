import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (p) => readFileSync(new URL(`../src/${p}`, import.meta.url), "utf8");

// The phone's board sheets took the class a cheat sheet's page already had: every cheat sheet tab was laid over its own
// buttons, with no columns and nothing to scroll.
test("a cheat sheet's page does not share its class with the phone's full-screen sheets", () => {
  assert.match(read("styles.css"), /\.mz-sheet \{ position: absolute/);
  assert.doesNotMatch(read("components/Study/StudyTab.tsx"), /className="mz-sheet\b/);
});
