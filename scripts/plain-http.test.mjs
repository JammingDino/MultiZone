import test from "node:test";
import assert from "node:assert/strict";
import { uuid } from "../src/lib/plainHttp.ts";

test("ids made without the browser's own maker are valid and differ", () => {
  const all = Array.from({ length: 2000 }, uuid);
  for (const id of all) assert.match(id, /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
  assert.equal(new Set(all).size, all.length);
});
