import test from "node:test";
import assert from "node:assert/strict";
import { mergeAnswers } from "../src/lib/quizAnswers.ts";

const q = (lastChoice, attempts) => [{ id: "a", lastChoice, attempts }];
const none = new Set();

test("a quiz shows an answer given again elsewhere, and nothing old comes back (T426)", () => {
  assert.deepEqual(mergeAnswers({ a: 0 }, q(2, 2), new Map([["a", 1]]), none), { a: 2 }); // answered again in the popped-out tab
  assert.deepEqual(mergeAnswers({ a: 1 }, q(0, 1), new Map([["a", 1]]), none), { a: 1 }); // just clicked here, a slow read
  assert.deepEqual(mergeAnswers({}, q(0, 1), new Map([["a", 1]]), new Set(["a"])), {}); // "Retry" here stays cleared
  assert.deepEqual(mergeAnswers({}, q(2, 2), new Map([["a", 1]]), new Set(["a"])), { a: 2 }); // until it is answered anew
  assert.deepEqual(mergeAnswers({}, q(0, 1), new Map(), none), { a: 0 }); // the first read restores
});
