// What keeps chats close up on a board cheap: what was read for a card is kept for a few chats only and asked for again after a
// failure, never in a tight loop (ChatReads, src/lib/gridCards.ts); a long block shows only its end on a card, looking the same
// (groupEnd), and plain words still being written skip the parser (plainWords, both src/lib/markdownBlocks.ts).
import test from "node:test";
import assert from "node:assert/strict";
import { ChatReads, retryIn } from "../src/lib/gridCards.ts";
import { groupEnd, groupStart, plainWords } from "../src/lib/markdownBlocks.ts";

const settle = async () => { for (let i = 0; i < 5; i++) await Promise.resolve(); };

test("a chat is read once, and again only when it has moved on", async () => {
  let reads = 0; const told = [], r = new ChatReads(5, async () => ++reads, (c) => told.push(c));
  assert.equal(r.get("a", 10), null); r.get("a", 10); await settle();
  assert.equal(r.get("a", 10), 1);
  assert.deepEqual([reads, told], [1, ["a"]]);
  assert.equal(r.get("a", 11), 1, "the old words show until the new ones come"); await settle();
  assert.equal(r.get("a", 11), 2);
});

test("a failed read is asked for again on its own, later each time, and never in between", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"] });
  let reads = 0, up = false; const told = [];
  const r = new ChatReads(5, async () => { reads++; if (!up) throw new Error("down"); return "words"; }, (c) => { told.push(c); r.get(c, 10); });
  r.get("a", 10); await settle();
  for (let i = 0; i < 50; i++) r.get("a", 10 + i); // a card drawn again and again, its chat moving on
  await settle(); assert.equal(reads, 1);
  t.mock.timers.tick(1000); await settle(); assert.equal(reads, 2);
  t.mock.timers.tick(1000); await settle(); assert.equal(reads, 2, "2 s the second time");
  up = true; t.mock.timers.tick(1000); await settle(); assert.equal(reads, 3);
  assert.equal(r.get("a", 10), "words");
  assert.equal(retryIn(30), 60_000);
});

test("only the chats last asked for are kept, and one let go of while it was read stays gone", async () => {
  const told = [], r = new ChatReads(2, async (c) => c, (c) => told.push(c));
  for (const c of ["a", "b"]) r.get(c, 1);
  await settle(); r.get("a", 1); r.get("c", 1); await settle(); // b was asked for longest ago
  assert.deepEqual(["a", "b", "c"].map((c) => r.peek(c)), ["a", null, "c"]);
  r.keep((c) => c !== "a"); assert.equal(r.peek("a"), null); // locked or deleted
  told.length = 0; r.get("d", 1); r.drop("d"); await settle();
  assert.deepEqual([r.peek("d"), told], [null, []]);
});

test("a long block of code or list shows its end as it was; what can't be cut comes back whole", () => {
  const code = "```ts\n" + Array.from({ length: 400 }, (_, i) => `const line${i} = ${i};`).join("\n"), end = groupEnd(code, 1000);
  assert.ok(end.startsWith("```ts\nconst line") && code.endsWith(end.slice(6)) && end.length >= 900 && end.length <= 1510);
  const list = Array.from({ length: 200 }, (_, i) => `${i + 1}. item\n   - under it`).join("\n");
  assert.match(groupEnd(list, 500), /^\d+\. item\n/);
  assert.ok(list.endsWith(groupEnd(list, 500)));
  for (const whole of ["| a | b |\n|---|---|\n" + "| 1 | 2 |\n".repeat(300), "$$x$$ " + "word ".repeat(900), "short"]) assert.equal(groupEnd(whole, 500), whole);
});

test("a long paragraph is never cut inside bold or code, and its start stays put for a while", () => {
  const p = "some **bold words that run on** and `code here too` again ".repeat(80);
  const end = groupEnd(p, 1000);
  assert.ok(end.length < 1600 && p.endsWith(end));
  assert.equal((end.match(/\*\*/g) ?? []).length % 2, 0); assert.equal((end.match(/`/g) ?? []).length % 2, 0);
  assert.equal(groupEnd(p + "more", 1000), end + "more");
});

test("only plain words skip the parser", () => {
  for (const s of ["The next step is to weigh them (twice), then: done.", "0001 0002 0003", "It's 5 - 3 = 2"]) assert.ok(plainWords(s), s);
  for (const s of ["", "- item", "1. item", "# Head", "a **b**", "see https://x.y", "www.x.y", "a@b.c", "two\nlines", "a `b`", "$x$", "1.", "    code", "a &amp; b", "[x]"]) assert.ok(!plainWords(s), s);
});

test("a finished answer's card draws only the start of a long group, cut at a line", () => {
  const code = "```ts\n" + Array.from({ length: 400 }, (_, i) => `const line${i} = ${i};`).join("\n") + "\n```", start = groupStart(code, 1000);
  assert.ok(code.startsWith(start) && start.length >= 1000 && start.length < 1100 && start.endsWith(";"));
  for (const whole of ["| a | b |\n|---|---|\n" + "| 1 | 2 |\n".repeat(300), "short", "word ".repeat(900)]) assert.equal(groupStart(whole, 500), whole);
});
