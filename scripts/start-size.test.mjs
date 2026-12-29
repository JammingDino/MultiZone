import { test } from "node:test";
import assert from "node:assert/strict";
import { gzipSync } from "node:zlib";
import { startSize } from "./start-size.ts";

test("the start-up size counts the start-up chunks and what they import at once, not what is asked for later", () => {
  const chunk = (code, imports = [], moduleIds = []) => ({ type: "chunk", code, imports, moduleIds });
  const bundle = {
    "index.js": chunk("boot", [], ["/x/src/boot.ts"]),
    "main.js": chunk("main", ["shared.js"], ["/x/src/main.tsx"]),
    "shared.js": chunk("shared", ["main.js"]),
    "later.js": chunk("later", ["shared.js"]),
    "guest.js": chunk("guest", [], ["/x/src/guest/board.ts"]),
  };
  assert.equal(startSize(bundle), ["boot", "main", "shared"].reduce((n, c) => n + gzipSync(c).length, 0));
});
