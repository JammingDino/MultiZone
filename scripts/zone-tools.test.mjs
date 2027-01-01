import test from "node:test";
import assert from "node:assert/strict";
import { parseTools } from "../src/lib/zoneTools.ts";

test("a tool list that can't be read is no tools, not a crash", () => {
  assert.deepEqual(parseTools('["read_file"]'), ["read_file"]);
  for (const bad of ["", "not json", "{}", '"read_file"', "null"]) assert.deepEqual(parseTools(bad), [], bad);
});
