// Chats as live cards on a board (The Grid, step 1): what a card shows (src/lib/gridCards.ts), and that a chat card's
// chat never goes out in a picture or in the board's text (the guest rule; the server's half is in src-tauri's
// remote/share.rs tests).
import test from "node:test";
import assert from "node:assert/strict";
import { READ_MIN, blocksOf, cardTone, chatsByState, levelOf, onCards, overCards, pictureItems, readingView, stateOf, tailOf } from "../src/lib/gridCards.ts";
import { cleanItems, eraseAt, itemsText } from "../src/lib/board.ts";

const card = { t: "chat", chat: "c-secret", x: 10, y: 20, w: 440, h: 320, u: "k1" };
const facts = { exists: true, locked: false, streaming: null, approvals: 0, questions: 0, unseen: false };

test("what a card shows goes by its width on screen, not by the zoom", () => {
  assert.deepEqual([levelOf(60), levelOf(119), levelOf(120), levelOf(225), levelOf(226), levelOf(900)], [0, 0, 1, 1, 2, 2]);
});

test("a card says its state in a word, so colour is never the only sign", () => {
  assert.deepEqual(stateOf("", facts), { state: "private", word: "Private chat" });
  assert.equal(stateOf("c", { ...facts, exists: false }).word, "This chat was deleted");
  assert.equal(stateOf("c", { ...facts, locked: true, approvals: 1 }).state, "locked", "a locked chat shows nothing, not even that it waits");
  assert.equal(stateOf("c", { ...facts, approvals: 1, streaming: { content: "x" } }).state, "needs", "needing you comes before working");
  assert.equal(stateOf("c", { ...facts, questions: 1 }).word, "Needs your answer");
  assert.equal(stateOf("c", { ...facts, streaming: { runningTool: "read_file" } }).word, "Using read file");
  assert.equal(stateOf("c", { ...facts, streaming: { content: "hi" } }).word, "Writing");
  assert.equal(stateOf("c", { ...facts, unseen: true }).state, "done");
  assert.equal(stateOf("c", facts).state, "idle");
  // Each state has its own colours, on light paper and dark.
  for (const light of [true, false]) assert.equal(new Set(["needs", "Working", "Done · new", "idle"].map((s) => cardTone(s, light).edge)).size, 4);
});

test("a card keeps only the end of its chat that fits, laid out as blocks", () => {
  const long = Array.from({ length: 200 }, (_, i) => `Paragraph ${i} says a fair amount about nothing much.`).join("\n\n");
  const tail = tailOf([{ role: "user", text: "Write a lot" }, { role: "assistant", text: long }], 300);
  assert.ok(tail.reduce((n, b) => n + b.s.length, 0) <= 320, "about what fits, not 400 words");
  assert.match(tail.at(-1).s, /Paragraph 199/, "the newest words last");
  assert.ok(!tail.some((b) => b.k === "you"), "the ask is long out of reach");
  assert.deepEqual(tailOf([{ role: "user", text: "Hi **there**" }, { role: "assistant", text: "Hello" }], 300).map((b) => [b.k, b.s]), [["you", "Hi there"], ["p", "Hello"]]);
  assert.deepEqual(blocksOf("# Plan\n- one\n- two\n\n```js\nlet a = 1\n```\nDone, see [docs](http://x)").map((b) => b.k + ":" + b.s), ["h:Plan", "li:one", "li:two", "code:let a = 1", "p:Done, see docs"]);
  assert.deepEqual(blocksOf("```\nstill writing").map((b) => b.k), ["code"], "code still being written shows");
});

test("a chat card is a board item the canvas keeps, and the eraser skips", () => {
  assert.equal(cleanItems([card, { t: "chat", x: 0, y: 0, w: 0, h: 5, chat: "c" }, { t: "chat", x: 0, y: 0, w: 5, h: 5 }]).length, 1, "a card needs a size and a chat (\"\" for a private box)");
  assert.equal(cleanItems([{ ...card, chat: "" }]).length, 1);
  assert.equal(eraseAt([card], 100, 100, 10).length, 1);
});

test("nothing of a chat goes out in a picture of the board or its text", () => {
  const items = [{ t: "note", x: 0, y: 0, w: 10, h: 10, s: "hi", bg: "#ff0" }, card];
  const pic = pictureItems(items);
  assert.equal(pic[0], items[0], "the rest as it is");
  assert.deepEqual(pic[1], { t: "chat", chat: "", x: 10, y: 20, w: 440, h: 320 }, "an empty private box, no id");
  assert.ok(!JSON.stringify(pic).includes("c-secret"));
  // An export that was asked to include the chats gives them their names: those go out as given.
  const dressed = { ...card, title: "Plans", state: "Idle", words: "the end" };
  assert.equal(pictureItems([dressed])[0], dressed);
  assert.equal(itemsText(items).split("\n")[1], "- chat card at 10,20");
  assert.ok(!itemsText(items).includes("c-secret"));
  assert.equal(pictureItems([items[0]]).length, 1);
});

test("clicking into a card glides only as far as it must: zoomed in to reading size, never out, and centred", () => {
  const c = { x: 100, y: 100, w: 440, h: 320 };
  assert.equal(readingView(c, 1600, 1000, { x: 0, y: 0, z: 1 }), null, "in sight and big enough: the view stays");
  const far = readingView(c, 1600, 1000, { x: 0, y: 0, z: 0.25 });
  assert.ok(far && far.z * c.w >= READ_MIN[0] && far.z * c.h >= READ_MIN[1], "a small card comes up to reading size");
  assert.ok(Math.abs(far.x + (c.x + c.w / 2) * far.z - 800) < 1e-6 && Math.abs(far.y + (c.y + c.h / 2) * far.z - 500) < 1e-6, "and to the middle");
  const off = readingView(c, 1600, 1000, { x: -2000, y: 0, z: 2 });
  assert.ok(off && off.z <= 2 && off.z * c.w <= 1600 - 96, "a big card out of sight comes into view whole");
  const near = readingView(c, 1600, 1000, { x: -150, y: 0, z: 0.9 }); // big enough, half out of sight
  assert.ok(near && near.z >= 0.9, "never zoomed out to read");
});

test("ink on a card is drawn above it and moves with it; ink beside it is not", () => {
  const items = [
    { t: "stroke", c: "ink", w: 2, p: [0, 0, 0.5, 5, 5, 0.5] }, // under, before the card
    { t: "chat", chat: "c1", x: 100, y: 100, w: 200, h: 100 },
    { t: "stroke", c: "ink", w: 2, p: [150, 150, 0.5, 160, 160, 0.5] }, // on it
    { t: "stroke", c: "ink", w: 2, p: [280, 190, 0.5, 330, 230, 0.5] }, // across its edge, middle outside
    { t: "stroke", c: "ink", w: 2, p: [800, 800, 0.5, 810, 810, 0.5] }, // far away
    { t: "frame", x: 0, y: 0, w: 1000, h: 1000 },
  ];
  assert.deepEqual(overCards(items), { items: [2, 3], cards: [1] });
  assert.deepEqual(overCards(items.filter((it) => it.t !== "chat")), { items: [], cards: [] }, "no cards: nothing more to draw");
  assert.deepEqual(onCards(items, [1]), [2], "only what lies on it goes with it");
  assert.deepEqual(onCards(items, [0]), [], "a stroke carries nothing");
});

test("the phone's list: needs you, then working, then the rest", () => {
  const l = chatsByState([{ state: "idle", k: 1 }, { state: "working", k: 2 }, { state: "needs", k: 3 }, { state: "done", k: 4 }]);
  assert.deepEqual([l.needs.map((c) => c.k), l.working.map((c) => c.k), l.rest.map((c) => c.k)], [[3], [2], [1, 4]]);
});
