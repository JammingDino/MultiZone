// A tool's long ids and numbers are shown digit for digit (src/lib/exactJson.ts), on the approval card too.
import test from "node:test";
import assert from "node:assert/strict";
import { prettyJson, readJson } from "../src/lib/exactJson.ts";
import { askedOf } from "../src/components/Message/visuals/families.ts";

const text = '{"id":1234567890123456789,"n":5,"v":1.0,"s":"x"}';

test("an id past what a number holds is not rounded", () => {
  assert.deepEqual(readJson(text), { id: "1234567890123456789", n: 5, v: 1, s: "x" });
  assert.equal(prettyJson(text), '{\n  "id": 1234567890123456789,\n  "n": 5,\n  "v": 1.0,\n  "s": "x"\n}');
  assert.equal(prettyJson("not json"), "not json");
  assert.match(askedOf("mcp__shop__refund", text).call, /1234567890123456789/);
});
