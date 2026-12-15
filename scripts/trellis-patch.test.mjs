import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { patchTrellis, TRELLIS } from "./trellis-patch.ts";

const read = (p) => readFileSync(new URL(`../node_modules/@danfessler/trellis/${p}`, import.meta.url), "utf8");

// A failure here means Trellis was updated: check it still hides tabs and reveals the picked one the way trellis-patch.ts says.
test("the installed Trellis is the one the app's changes were written for", () => {
  assert.equal(JSON.parse(read("package.json")).version, TRELLIS);
  const out = patchTrellis(read("dist/index.js"));
  // Nothing else may hide a surface in the way every element inside inherits.
  assert.deepEqual(out.match(/set(Style|Attr)\([\w.]*shell, "(visibility|inert)"/g), ['setStyle(shell, "visibility"', 'setAttr(shell, "inert"']);
  assert.throws(() => patchTrellis(out), /is not the/);
});

test("the build puts the changes in, and the stylesheet skips what they mark", () => {
  const at = (p) => readFileSync(new URL(`../${p}`, import.meta.url), "utf8");
  assert.match(at("vite.config.ts"), /patchTrellis\(/);
  assert.match(at("src/styles.css"), /\[data-behind\] > \[data-trellis-part="content"\][^{]*\{\s*content-visibility: hidden/);
});
