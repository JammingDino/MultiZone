import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

test("a sidebar search hit sets who said it apart with a colon that shows, as Everything does", () => {
  const src = readFileSync(new URL("../src/components/Sidebar/ChatSearch.tsx", import.meta.url), "utf8");
  assert.ok(src.includes('{hit.role === "user" ? "You" : "Reply"}:{" "}'));
});
