// The top bar shows an approval unless its in-chat card is reachable (Q23).
import test from "node:test";
import assert from "node:assert/strict";
import { queueForBar } from "../src/lib/approvalHere.ts";

const q = [{ key: "a" }, { key: "b::z" }, { key: "c" }];

test("a chat in view keeps its approval out of the bar; every other chat stays in it", () => {
  assert.deepEqual(queueForBar(q, new Set(["a"])).map((i) => i.key), ["b::z", "c"]);
});

test("nothing known to be reachable means the bar shows everything", () => {
  assert.equal(queueForBar(q, new Set()).length, 3);
});

test("a perspective approval is its own key: the chat's primary card does not hide it", () => {
  assert.deepEqual(queueForBar([{ key: "b" }, { key: "b::z" }], new Set(["b"])).map((i) => i.key), ["b::z"]);
});
