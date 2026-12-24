// The same diagram shown twice, then a change of colours: a redraw under an id already on the page came out empty.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

test("each drawing of a diagram gets an id of its own", () => {
  const src = readFileSync(new URL("../src/components/Renderers/MermaidBlock.tsx", import.meta.url), "utf8");
  assert.match(src, /const renderId = `mermaid-\$\{\+\+drawings\}`;/);
  assert.doesNotMatch(src, /useId/);
});
