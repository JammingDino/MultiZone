// The five places at the foot of a narrowed sidebar: icons alone, never words over words.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

test("a narrow sidebar drops the foot labels from sight, not from the names", () => {
  const src = readFileSync(new URL("../src/components/Sidebar/Sidebar.tsx", import.meta.url), "utf8");
  assert.match(src, /<span className="sr-only @\[14rem\]:not-sr-only">\{label\}<\/span>/);
});
