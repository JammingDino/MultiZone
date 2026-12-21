// The top bar shows an approval unless its in-chat card is reachable (Q23).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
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

test("a call asked about with a reason shows it wherever it can be approved: the bar, its list and the card", () => {
  const src = (f) => readFileSync(new URL(`../src/components/${f}`, import.meta.url), "utf8");
  assert.equal(src("Remote/ApprovalQueue.tsx").match(/data-testid="approval-reason"/g)?.length, 2);
  assert.match(src("Chat/ChatPanel.tsx"), /\{parsedArgs\.submits\}/);
});
