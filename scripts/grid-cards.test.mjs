// Chats as live cards on a board (The Grid, step 1): what a card shows (src/lib/gridCards.ts), and that a chat card's
// chat never goes out in a picture or in the board's text (the guest rule; the server's half is in src-tauri's
// remote/share.rs tests).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { plannedCount, askReach, USE_MIN, usedBox, farPlan, farTall, namesBeside, roomUnder, isFar, inSight, reviewReads, through, waitingSize, READ_MIN, REVIEW_SIZE, blocksOf, reviewPlaces, reviewWord, chatsByState, chipWord, gistOf, goalLayout, goalLines, goalSize, WIDGET_SIZE, joinRows, landingView, levelOf, onCards, overCards, pictureItems, readingView, spendDays, stateOf, stateOfWord, subState, tailOf, toolTarget, whenWord } from "../src/lib/gridCards.ts";
import { cleanItems, eraseAt, itemsText, undrawn } from "../src/lib/board.ts";
import { saveSeen, seenOf, seeShown } from "../src/lib/chatSeen.ts";

const card = { t: "chat", chat: "c-secret", x: 10, y: 20, w: 440, h: 320, u: "k1" };
const facts = { exists: true, locked: false, streaming: null, approvals: 0, questions: 0, unseen: false };

test("what a card shows goes by its size on screen, not by the zoom", () => {
  assert.deepEqual([levelOf(60), levelOf(199), levelOf(200), levelOf(279), levelOf(280), levelOf(900)], [0, 0, 1, 1, 2, 2]);
  assert.deepEqual([levelOf(600, 100), levelOf(600, 140)], [0, 1], "a wide low card has no room for the chat");
});

test("a card says its state in a word, so colour is never the only sign", () => {
  assert.deepEqual(stateOf("", facts), { state: "private", word: "Private chat" });
  assert.equal(stateOf("c", { ...facts, exists: false }).word, "This chat was deleted");
  assert.equal(stateOf("c", { ...facts, locked: true, approvals: 1 }).state, "locked", "a locked chat shows nothing, not even that it waits");
  assert.equal(stateOf("c", { ...facts, approvals: 1, streaming: { content: "x" } }).state, "needs", "needing you comes before working");
  assert.equal(stateOf("c", { ...facts, questions: 1 }).word, "Needs your answer");
  const planned = stateOf("c", { ...facts, plan: true });
  assert.deepEqual([planned.state, planned.word, stateOfWord(planned.word)], ["needs", "A plan is waiting for you", "needs"]);
  assert.equal(stateOf("c", { ...facts, plan: true, approvals: 1 }).word, "Needs you", "the call to approve comes first");
  assert.equal(stateOf("c", { ...facts, streaming: { runningTool: "read_file" } }).word, "Using read file");
  assert.equal(stateOf("c", { ...facts, streaming: { content: "hi" } }).word, "Writing");
  assert.equal(stateOf("c", { ...facts, unseen: true }).state, "done");
  assert.equal(stateOf("c", facts).state, "idle");
  // Every state has a short word for the chip, at any size.
  assert.deepEqual([["needs", "Needs your answer"], ["working", "Using read file"], ["done", "Done · new"], ["idle", "Idle"], ["private", "Private chat"], ["finished", "✓ Done · 2 tries"]].map((a) => chipWord(...a)), ["Needs you", "Working", "New answer", "Idle", "Private chat", "Done"]);
  assert.deepEqual(["Needs your OK", "Using read file", "Done · new", "Locked", "Idle"].map(stateOfWord), ["needs", "working", "done", "locked", "idle"]);
});

test("a card says when its chat last moved on in words that do not go stale", () => {
  const now = new Date(2026, 11, 21, 9, 30), at = (d, h) => new Date(2026, 11, d, h, 5).getTime();
  assert.match(whenWord(at(21, 8), now), /8.05/);
  assert.match(whenWord(at(20, 23), now), /^\D+$/, "yesterday evening is a day, not a time");
  assert.match(whenWord(at(1, 8), now), /1/);
});

test("a card's messages are those read for it and those heard of since, once each and in order", () => {
  const m = (id, createdAt) => ({ id, createdAt }), read = [m("a", 1), m("b", 2)];
  assert.equal(joinRows(read, undefined), read);
  assert.equal(joinRows(read, []), read);
  assert.deepEqual(joinRows(read, [m("b", 2), m("c", 3)]).map((x) => x.id), ["a", "b", "c"]);
  const live = [m("a", 1), m("b", 2), m("c", 3)];
  assert.equal(joinRows(read, live), live, "the window's own list when it has them all");
});

test("the spend widget's line is the last seven days, a day with no spend at nothing", () => {
  const days = [{ day: "2026-12-01", cost: 9 }, { day: "2026-12-19", cost: 1 }, { day: "2026-12-21", cost: 2 }, { day: "2026-12-21", cost: 0.5 }, { day: "2026-12-20", cost: null }];
  assert.deepEqual(spendDays(days, new Date(2026, 11, 21)), [0, 0, 0, 0, 1, 0, 2.5]);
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

test("a preview starts at a word, never inside a list or checkbox mark", () => {
  assert.deepEqual(blocksOf("- [ ] Book it\n* [x] Pay").map((b) => b.k + ":" + b.s), ["li:Book it", "li:Pay"]);
  const list = Array.from({ length: 60 }, (_, i) => `- [ ] Right when the clocks go forward ${i}`).join("\n");
  for (let chars = 80; chars < 400; chars++) {
    const [first] = tailOf([{ role: "assistant", text: list }], chars);
    assert.match(first.s, /^(… )?[A-Za-z0-9]/, `${chars}: ${first.s}`);
    assert.ok(!first.s.startsWith("…") || first.k === "p", "what is cut is not a list line any more");
  }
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
  const bars = { l: 0, t: 50, r: 280, b: 110 }, clear = readingView(c, 850, 1000, { x: 0, y: 0, z: 1.2 }, bars);
  assert.ok(clear && clear.x + c.x * clear.z >= 0 && clear.x + (c.x + c.w) * clear.z <= 850 - 280, "clear of the bars and the panel");
  const low = readingView(c, 850, 340, { x: 0, y: 0, z: 0.3 }, bars); // 180 between the bars: less than a chat can be used at
  assert.ok(low.z * c.w >= READ_MIN[0] && low.z * c.h >= READ_MIN[1], "a short pane still brings it to the size its chat opens at");
  assert.ok(Math.abs(low.y + (c.y + c.h) * low.z - 230) < 1e-6, "with its foot, where the buttons are, above the toolbar");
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

// ── Step 3: goals in detail ──
const goalItem = { t: "goal", goal: "g-secret", x: 0, y: 0, w: 1880, h: 900, u: "k2" };
const plan = (statuses) => ({ leadChatId: "lead", items: statuses.map((status, i) => ({ id: `i${i}`, title: `Step ${i + 1}`, status, chatId: status === "pending" ? null : `c${i}`, attempts: status === "pending" ? 0 : 1, spentUsd: 0.1 * i })) });

test("a goal frame lays its lead on the left and its sub-agents on its line, in order, inside the frame", () => {
  const s = goalLayout(goalItem, plan(["merged", "working", "working", "failed", "pending", "pending"]));
  assert.ok(s.lead && s.lead.x + s.lead.w < s.slots[0].x, "the lead first, on the left");
  assert.deepEqual(s.slots.map((t) => t.above), [true, false, true, false, true, false], "one above the line, one below");
  for (const t of [s.lead, ...s.slots]) assert.ok(t.x >= 0 && t.y >= 0 && t.x + t.w <= 1880 && t.y + t.h <= 900, `inside the frame: ${JSON.stringify(t)}`);
  for (let i = 2; i < s.slots.length; i++) assert.ok(s.slots[i].jx > s.slots[i - 2].jx, "left to right in the plan's order");
  const [merged, working, , failed, pending] = s.slots;
  assert.ok(merged.h < failed.h && failed.h < working.h && pending.h < failed.h, "finished ones small, working ones big");
  assert.ok(merged.y + merged.h <= s.trunkY && working.y >= s.trunkY, "above and below the line");
  const [w, h] = goalSize(6);
  assert.ok(w === 1560 && h === 900 && goalSize(2)[0] === goalSize(4)[0] && goalSize(4)[0] < w, "a column of two for each pair, room for at least four");
});

test("the line into a working sub-agent is lit, merged work fills the line in, the rest are branches", () => {
  const s = goalLayout(goalItem, plan(["merged", "working", "pending", "failed"]));
  const L = goalLines(s);
  assert.deepEqual(L.stems.map((t) => t.kind), ["finished", "lit", "waiting", "failed"]);
  assert.ok(L.stems[1].d.startsWith(`M${s.x0} `), "lit from the lead along the line");
  assert.ok(L.done.endsWith(`H${s.slots[0].jx}`), "filled in up to the merged one");
  assert.equal(goalLines(goalLayout(goalItem, plan(["working", "pending"]))).done, "", "nothing merged: nothing filled in");
});

test("a sub-agent's card says its state: finished, failed and waiting by the item, working by its chat", () => {
  const working = { state: "working", word: "Using bash: npm test" }, idle = { state: "idle", word: "Idle" };
  assert.deepEqual(subState("merged", idle), { state: "finished", word: "✓ Merged" });
  assert.equal(subState("failed", idle).state, "failed");
  assert.deepEqual(subState("working", working), working);
  assert.deepEqual(subState("working", idle), { state: "working", word: "Checking the work" }, "between its turns: the merge and the tests");
  assert.equal(subState("merged", { state: "needs", word: "Needs you" }).state, "needs", "waiting on you comes first");
  assert.equal(toolTarget('{"command":"npm test","timeout":5}'), "npm test");
  assert.equal(toolTarget('{"path":"src/a.ts","content":"x'), "src/a.ts");
  assert.equal(toolTarget('{"conte'), "");
  assert.equal(stateOf("c", { ...facts, streaming: { runningTool: "bash", pendingTools: [{ name: "bash", args: '{"command":"cargo test"}' }] } }).word, "Using bash: cargo test");
});

test("nothing of a goal goes out in a picture of the board, its text or past the item check", () => {
  assert.equal(cleanItems([goalItem, { t: "goal", x: 0, y: 0, w: 5, h: 5 }]).length, 1, "a goal frame needs its goal");
  assert.equal(eraseAt([goalItem], 100, 100, 10).length, 1, "the eraser skips it");
  const pic = pictureItems([goalItem]);
  assert.deepEqual(pic[0], { t: "chat", chat: "", x: 0, y: 0, w: 1880, h: 900 }, "a private box");
  assert.ok(!JSON.stringify(pic).includes("g-secret") && !itemsText([goalItem]).includes("g-secret"));
  assert.match(itemsText([goalItem]), /^- goal frame at /);
});

// ── Step 5: review cards and pictures ──

test("an agent's picture goes out in a picture of the board only with its chat", () => {
  const pic = { t: "image", x: 10, y: 360, w: 420, h: 210, src: "data:image/png;base64,c2VjcmV0", from: "c-secret" };
  const out = pictureItems([card, pic]);
  assert.deepEqual(out[1], { t: "chat", chat: "", x: 10, y: 360, w: 420, h: 210 }, "a private box where it is");
  assert.ok(!JSON.stringify(out).includes("c2VjcmV0"));
  const dressed = { ...card, title: "Plans", state: "Idle" };
  assert.equal(pictureItems([dressed, pic])[1], pic, "an export that includes the chats shows it");
  const own = { ...pic, from: undefined };
  assert.equal(pictureItems([own])[0], own, "a picture of the user's own stays as it is");
});

test("a review card stays where it is until something really lies on its place", () => {
  const a = { x: 0, y: 0, w: 440, h: 320 }, wants = [{ kind: "approval", of: a }, { kind: "question", of: a }];
  const [r1, r2] = reviewPlaces(wants, [a]);
  const ink = { x: 600, y: 100, w: 40, h: 40 }; // lies on the right of it
  assert.notDeepEqual(reviewPlaces(wants, [a, ink]).map((b) => b.x), [r1.x, r2.x], "with nothing remembered, it goes round the ink");
  assert.deepEqual(reviewPlaces(wants, [a, { x: 2000, y: 0, w: 10, h: 10 }], [r1, r2]), [r1, r2], "something added beside it, not on it: it stays");
  assert.notDeepEqual(reviewPlaces(wants, [a, ink], [r1, r2]), [r1, r2], "something now on it: it moves");
  const [m] = reviewPlaces(wants.slice(0, 1), [a], [r1]);
  assert.deepEqual(m, r1, "one of a pair gone: the other still stays");
});

test("review cards stand in a column beside what they belong to, clear of other cards", () => {
  const a = { x: 0, y: 0, w: 440, h: 320 }, b = { x: 480, y: 0, w: 440, h: 320 };
  const [r1, r2] = reviewPlaces([{ kind: "approval", of: b }, { kind: "question", of: b }], [a, b]);
  assert.deepEqual(r1, { x: 944, y: 0, w: 440, h: 340 }, "on the right");
  assert.deepEqual(r2, { x: 944, y: 364, w: 400, h: 300 }, "the next under it");
  const [l] = reviewPlaces([{ kind: "question", of: a }], [a, b]);
  assert.equal(l.x, -24 - 400, "the right is taken by the next card: on the left");
  const c = { x: -500, y: 0, w: 440, h: 320 };
  const [u] = reviewPlaces([{ kind: "changes", of: a }], [a, b, c]);
  assert.deepEqual([u.x, u.y], [0, 344], "both sides taken: under it");
  // Nothing on the board is ever under one, whatever it is; what the chat itself lies in doesn't count.
  const round = [a, { x: 460, y: 0, w: 60, h: 900 }, { x: -200, y: 100, w: 100, h: 20 }, { x: 0, y: 340, w: 440, h: 100 }, { x: 0, y: -900, w: 200, h: 880 }], frame = { x: -50, y: -50, w: 3000, h: 2000 };
  const [p, p2] = reviewPlaces([{ kind: "approval", of: a }, { kind: "question", of: a }], [frame, ...round]);
  for (const q of [p, p2]) assert.ok(!round.some((k) => q.x < k.x + k.w && q.x + q.w > k.x && q.y < k.y + k.h && q.y + q.h > k.y));
  assert.deepEqual([p.x, p.y], [544, 0], "past the nearest thing in the way, not at the far end of the board");
  const two = reviewPlaces([{ kind: "goal", of: a }, { kind: "goal", of: { ...a } }], []);
  assert.notEqual(two[0].x, two[1].x, "two groups never stand on each other");
  assert.deepEqual(REVIEW_SIZE.approval, [440, 340]);
  assert.equal(reviewWord("changes", 2), "2 changes to look over");
  assert.equal(reviewWord("approval"), "A tool waits for your yes");
});

test("what is in sight goes by where the view is now, whichever view the cards were laid out for", () => {
  const w = { x: 1100, y: 900, w: 380, h: 210 }, laid = { x: 12, y: 200, z: 0.96 }, now = { x: -1044, y: -664, z: 0.96 }; // a hop at the same zoom: the layer only slid
  assert.equal(inSight(w, laid, 390, 700, 0.5), false);
  assert.equal(inSight(w, now, 390, 700), true);
  assert.equal(inSight({ ...w, x: 1100 + 430 }, now, 390, 700), false);
  assert.equal(inSight({ ...w, x: 1100 + 430 }, now, 390, 700, 0.5), true, "near it: ready for a pan");
});

test("laid out for where the view will be, a card is where the board draws its box all the way there", () => {
  const card = [700, -300], at = (v, [x, y]) => [v.x + x * v.z, v.y + y * v.z], put = (p, [x, y]) => [p.x + x * p.k, p.y + y * p.k];
  const layer = { x: 40, y: 90, z: 0.3 }, end = { x: -500, y: 400, z: 0.83 }, onWay = { x: -200, y: 260, z: 0.5 };
  const [a, b] = put(through(layer, onWay), put(through(end, layer), at(end, card))), [x, y] = at(onWay, card);
  assert.ok(Math.abs(a - x) < 1e-9 && Math.abs(b - y) < 1e-9);
});

test("far out waiting cards grow only as far as halfway to each other, so none covers another's words", () => {
  const at = (x, y) => ({ x, y, w: 440, h: 320 }), row = [at(0, 0), at(480, 0), at(960, 0), at(960, 360), at(3000, 2000)];
  for (const z of [0.03, 0.06, 0.12, 0.18, 0.25]) {
    const drawn = row.map((c) => { const [w, h] = waitingSize(c, row.filter((o) => o !== c), z); return { x: (c.x + 220) * z - w / 2, y: (c.y + 160) * z - h / 2, w, h }; });
    drawn.forEach((a, i) => { drawn.forEach((b, k) => { if (k > i) assert.ok(a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y, `${i} and ${k} at ${z}`); }); assert.ok(a.w >= 440 * z && a.h >= 320 * z, "never smaller than its place"); });
  }
  assert.deepEqual(waitingSize(row[4], row.slice(0, 4), 0.06), [64, 40], "one with room is as big as it was");
});

test("\"N need you\" shows the card with its review card, or the review card alone where both would be too small to answer on", () => {
  const c = { x: 0, y: 0, w: 440, h: 320 }, r = { x: 464, y: 0, w: 440, h: 340 };
  assert.deepEqual(askReach(c, [r], 1000, 900), { x: 0, y: 0, w: 904, h: 340 });
  assert.equal(askReach(c, [r], 500, 900), r, "a narrow pane: the buttons first");
  assert.ok(reviewReads(r, (500 - 96) / r.w));
  assert.deepEqual(askReach(c, [], 390, 700), c);
});

test("the view comes to a new thing that can't be read from where it is, and stays put otherwise", () => {
  const w = { x: 0, y: 0, w: 380, h: 460 }, W = 1600, H = 1000, see = (b, v, chosen = false, w1 = W, h1 = H) => landingView(b, w1, h1, v, { l: 0, t: 60, r: 0, b: 140 }, chosen);
  assert.equal(landingView(w, 2400, 1500, { x: 0, y: 0, z: 0.8 }, { l: 0, t: 60, r: 0, b: 140 }, false, 1.5).z, 1.5, "on a 4K screen 80% is too far out to read, and it opens at 150%");
  const shown = (b, v) => [v.x + b.x * v.z, v.y + b.y * v.z, b.w * v.z, b.h * v.z].map(Math.round);
  assert.equal(see(w, { x: 600, y: 200, z: 1 }), null, "in sight and readable");
  for (const chosen of [false, true]) for (const z of [0.05, 0.11, 0.6, 9.31, 24]) assert.deepEqual(shown(w, see(w, { x: 0, y: 0, z }, chosen)), [610, 230, 380, 460], `at ${z} it comes to 100%, clear of the bars`);
  assert.deepEqual(see(w, { x: 1500, y: 200, z: 0.8 }), { x: 1600 - 12 - 304, y: 200, z: 0.8 }, "out of sight: slid over, no further than needed");
  assert.equal(see(w, { x: 1500, y: 200, z: 0.8 }, true), null, "dropped there by hand: the view stays");
  assert.deepEqual(shown(w, see(w, { x: 0, y: 0, z: 1 }, false, 390, 400)), [122, 72, 145, 176], "little room: still all of it");
  const big = { x: -500, y: 40, w: 1560, h: 900 };
  assert.deepEqual(shown(big, see(big, { x: 0, y: 0, z: 1 }, false, 390, 760)), [12, 234, 366, 211], "a goal on a phone: the whole of it, as its summary");
  assert.deepEqual(shown(w, landingView(w, W, H, { x: 0, y: 0, z: 9 }, { l: 0, t: 60, r: 300, b: 140 }, false)), [460, 230, 380, 460], "beside an open panel, not under it");
});

test("what this app can't draw is kept beside what it can: together they are the whole list", () => {
  const list = [card, { t: "hologram", x: 1 }, { t: "note", x: "a", y: 0, w: 1, h: 1, s: "", bg: "" }, null, { t: "widget", kind: "zz", x: 0, y: 0, w: 10, h: 10 }];
  assert.deepEqual([cleanItems(list).map((i) => i.t), undrawn(list)], [["chat", "widget"], [list[1], list[2], null]]);
  assert.deepEqual([undrawn(undefined), undrawn([card])], [[], []]);
});

test("a step's card says its last answer's opening, never code, figures or half a sentence", () => {
  const a = (text, cut) => [{ role: "user", text: "Go" }, { role: "assistant", text, cut }];
  assert.equal(gistOf(a("## Result\n\n```json\n{\"a\":1}\n```\n\nRead **nine** pages.\n\nThen more."), ""), "Read nine pages.");
  assert.equal(gistOf(a("1960 1970 1971\n\nWrote the summary.", true), ""), "Wrote the summary.");
  assert.equal(gistOf(a("1960 1970 1971", true), ""), "", "nothing worth saying: nothing");
  assert.equal(gistOf(a("Old."), "First.\n\nNow the second"), "Now the second", "while it writes, what it is on");
});

test("a new widget is as wide as the next, and two low ones stand level with a list; the app and its API agree", () => {
  const all = Object.entries(WIDGET_SIZE), rust = readFileSync(new URL("../src-tauri/src/commands/boards.rs", import.meta.url), "utf8");
  assert.deepEqual([...new Set(all.map(([, s]) => s[0]))], [380]);
  assert.deepEqual([...new Set(all.map(([, s]) => s[1]))].sort(), [218, 218 * 2 + 24]);
  for (const [k, [w, h]] of all) assert.ok(rust.includes(`("${k}", (${w}.0, ${h}.0))`), k);
});

test("a step's name is never cut to make room for the word beside it", () => {
  const step = (w) => farPlan(w, 80, { title: "Read the reviews", word: 4 });
  for (let w = 72; w < 400; w += 4) assert.ok(step(w).word !== "beside" || "Read the reviews".length * 0.56 * step(w).t < w - 60, `${w}`);
});

test("far out each thing says as much as fits its room, in whole lines of 12 px and up", () => {
  const goal = { title: "Trip plan for March", big: 1, of: 9, word: 9, need: true, bar: true, now: 60, sub: true, rows: 5 };
  for (const [w, h] of [[900, 500], [470, 270], [330, 190], [240, 150], [180, 90], [110, 60], [60, 30], [40, 20]]) for (const has of [goal, { title: "A chat with a long name to it", word: 11, now: 40, sub: true }, { title: "Tidy the logs", word: 9, now: 90, asks: true, sub: true }, { title: "Today's spend", big: 5, first: true, now: 24 }, { title: "Sort the inbox", word: 11, rows: 6 }]) {
    const p = farPlan(w, h, has), row = p.word === "under" ? 1.5 * p.s + p.gap : 0;
    const tall = p.lines * p.t * 1.22 + row + (p.big ? p.b * 1.05 + p.gap : 0) + (p.need ? p.s * 1.75 + p.gap : 0) + (p.bar ? 7 + p.gap : 0) + (p.rows ? p.rows * p.s * 1.7 + p.gap : 0) + (p.now ? p.now * p.s * 1.4 + p.gap : 0) + (p.sub ? p.s * 1.4 + p.gap : 0) + (p.marks === "under" ? p.s * 1.4 + p.gap : 0);
    assert.ok(tall <= h - 2 * p.pad + p.gap + 0.01 || (p.lines === 1 && !row) || w < 56, `${w} by ${h}: ${JSON.stringify(p)}`);
    assert.ok(Math.min(p.t, p.s) >= 12 && (p.lines || p.big || p.word), `${w} by ${h} says something, to read`);
  }
  const big = farPlan(470, 270, goal), small = farPlan(180, 90, goal);
  assert.ok(big.big && big.need && big.bar && small.lines && small.word && !small.now, "the name and how it is go last");
  assert.ok(farPlan(400, 110, { title: "Sort the inbox", word: 11, rows: 6 }).rows, "an automation's steps show");
  assert.ok(farPlan(262, 48, { title: "Summarise new mail", word: 19, rows: 4 }).rows + farPlan(262, 48, { title: "Summarise new mail", word: 19, rows: 4 }).marks.length, "and in a low one");
  assert.ok(farPlan(200, 46, { title: "Weekly backup check", word: 10, rows: 3 }).marks, "with no room for their names, how each went");
  assert.deepEqual([farPlan(300, 200, goal).of, farPlan(64, 50, { title: "Trip plan", big: 1, of: 9, first: true }).of], [true, false], "what a number is of never runs off the edge");
  assert.ok(farPlan(96, 40, { title: "Pick a colour", word: 9 }).lines, "one that needs you, however far out, keeps its name");
  const ask = { title: "Tidy the logs", word: 9, now: 90, asks: true, sub: true };
  assert.deepEqual([farPlan(130, 90, ask).now, farPlan(190, 190, ask).now, farPlan(190, 190, { ...ask, asks: false }).now], [0, 5, 2], "a question is there in lines enough to read, or not at all");
  assert.deepEqual([isFar(260, 0.44), isFar(260, 0.5), isFar(60, 1)], [true, false, false]);
  const steps = (w, h, long) => { const p = farPlan(w, h, { title: "Sort the photos", big: 1, of: 9, word: 7, bar: true, rows: 4, long }); return [p.cols, p.rows, p.two]; };
  assert.deepEqual(steps(540, 340, 10), [2, 2, false], "steps with short names stand side by side");
  assert.deepEqual(steps(540, 340, 40), [1, 4, false], "long ones under each other, whole, where there is room");
  assert.deepEqual(steps(330, 185, 40), [2, 1, false], "on one line, fewer of them, not three letters of each");
  assert.equal(farPlan(130, 25, { title: "Search the national library", word: 6 }).lines, 1, "a finished step one line high says its name");
  assert.deepEqual(steps(300, 420, 50), [1, 4, true], "or on two lines");
});

test("however much of the board the bars and panels cover, the view it goes to is one you can see", () => {
  const b = { x: 300, y: 200, w: 440, h: 320 };
  for (const W of [0, 40, 390, 1600]) for (const H of [0, 40, 700]) for (const r of [0, 380, 400, 2000]) for (const t of [0, 690, 900]) for (const z of [0.05, 1, 6]) {
    const clear = { l: 0, t, r, b: 60 }, v = { x: 0, y: 0, z };
    for (const to of [landingView(b, W, H, v, clear, true, 1.5), landingView(b, W, H, v, clear, false), readingView(b, W, H, v, clear)]) if (to) assert.ok(to.z > 0 && [to.x, to.y, to.z].every(Number.isFinite), JSON.stringify([W, H, clear, z, to]));
  }
});

test("a far-out goal's steps are laid out in the rows the plan gave them", () => {
  const src = readFileSync(new URL("../src/components/Board/cardFace.ts", import.meta.url), "utf8");
  assert.match(src, /^\s*list\.style\.gridTemplateRows = /m, "a statement of its own, not the tail of a comment");
});
test("far out a card is drawn as tall as its words need, but only over empty board", () => {
  const c = (x, y, h = 320) => ({ t: "chat", chat: `${x},${y}`, x, y, w: 440, h }), note = (x, y) => ({ t: "note", id: "n", x, y, w: 200, h: 100, s: "", bg: "#fff" });
  assert.deepEqual([75, 160, 364, 20].map((w) => Math.round(farTall(w))), [96, 96, 218, 26], "a tile, never a tower");
  assert.equal(roomUnder([c(0, 0), c(500, 0)]), Infinity, "a row with nothing under it");
  assert.equal(roomUnder([c(0, 0), c(500, 0), c(0, 360)]), 28, "rows: as far as the next, less a gap, all alike");
  assert.equal(roomUnder([c(0, 0), note(100, 330)]), 0, "a note close under it");
  assert.equal(roomUnder([c(0, 0), note(20, 100), note(460, 330)]), Infinity, "what lies on it or beside it is not in the way");
  assert.equal(roomUnder([{ t: "frame", id: "f", x: -24, y: -24, w: 900, h: 500, s: "" }, c(0, 0)]), 144, "it stays in its frame");
  assert.equal(roomUnder([c(0, 0), { ...c(900, 0, 60), sub: {} }, c(900, 100)]), Infinity, "a goal's own cards are not drawn taller");
});
test("a chat you go into has room for its words and its message box, whatever its card is", () => {
  const step = usedBox({ x: 0, y: 0, w: 150, h: 40 }), full = { x: 0, y: 0, w: 440, h: 320 };
  assert.ok(step.h > 100); assert.equal(usedBox(full), full);
  const to = readingView(step, 860, 900, { x: 0, y: 0, z: 0.5 }, undefined, 48, USE_MIN);
  assert.ok(step.w * to.z >= 400 && step.h * to.z >= 290 && to.x >= 0 && to.x + step.w * to.z <= 860, "all of it, in sight");
  assert.equal(readingView(full, 860, 900, { x: 100, y: 100, z: 0.95 }, undefined, 48, USE_MIN), null, "one near its own size stays");
});
test("a small widget keeps its whole name and number", () => {
  const p = farPlan(75, 96, { title: "Trip plan for March", big: 1, of: 9, short: 3, first: true, bar: true });
  assert.equal(p.lines, 2); assert.ok(p.big && !p.of && 3 * 0.64 * p.b <= 75 - 8, "1/5 is as wide as the tile, no wider");
});
test("a goal's card counts what the goal's page counts: an item left out of the plan is not waited for", () => {
  assert.equal(plannedCount([{ status: "merged" }, { status: "skipped" }, { status: "pending" }, { status: "failed" }]), 3);
  assert.doesNotMatch(readFileSync(new URL("../src/components/Board/chatCards.ts", import.meta.url), "utf8"), /const n = g\.items\.length|of \$\{steps\.length\}/);
});

test("a small card gives its name the second line before its state has one of its own", () => {
  // 5% zoom on a laptop: a goal's card about 60 by 41 on screen
  const p = farPlan(60, 41, { title: "Find a caterer for the summer fair", word: 9 });
  assert.equal(p.lines, 2);
  assert.equal(p.word, "mark");
  assert.ok(2 * p.t * 1.22 + p.gap <= 41 - 2 * p.pad + p.gap, "both lines fit");
  // a short name keeps how it is under it
  assert.equal(farPlan(60, 41, { title: "Tiles", word: 9 }).word, "below");
});

test("far out, goals' names stand beside them where every cut one has room, or none do", () => {
  const goal = (id, x, y, w = 1220) => ({ t: "goal", goal: id, x, y, w, h: 900 }), title = (id) => ({ a: "Move the shop to the new till", b: "Tax" })[id] ?? "Find a caterer for the summer fair";
  const column = [goal("a", 40, 40, 2580), goal("c", 40, 1020), goal("d", 40, 2000)], beside = (items, W, z = 0.05) => items.filter((it) => namesBeside(items, z, W, title).has(it)).length;
  assert.equal(beside(column, 856), 3); assert.equal(beside(column, 390), 3, "a phone");
  assert.equal(beside(column, 856, 0.154), 0, "near enough for whole names on them");
  assert.equal(beside(column, 200), 0, "they would run off a window this narrow");
  assert.equal(beside([...column, { t: "chat", chat: "x", x: 1300, y: 2100, w: 440, h: 320 }], 856), 0, "a card in the way of one");
  assert.equal(beside([...column, { t: "frame", id: "f", x: 0, y: 0, w: 2700, h: 3000 }], 856), 0, "a frame round them ends their room");
  assert.equal(beside([goal("b", 0, 0), goal("b", 0, 1000)], 856), 0, "short names are whole on them");
  const many = Array.from({ length: 900 }, (_, i) => goal("c", (i % 30) * 4000, Math.floor(i / 30) * 1000)), start = performance.now();
  namesBeside(many, 0.05, 9000, title); assert.ok(performance.now() - start < 200, "found at once on a board of 900");
});

test("an answer read in its chat is not called new on a board that was closed meanwhile; one never on screen is (T495)", () => {
  Object.assign(seenOf(), { read: 1, behind: 1 });
  seeShown([{ id: "read", updatedAt: 5 }, { id: "behind", updatedAt: 5 }, { id: "no-card", updatedAt: 5 }], (id) => id !== "behind");
  assert.deepEqual({ ...seenOf() }, { read: 5, behind: 1 });
});

test("what another window has read isn't written over", () => {
  const was = globalThis.localStorage;
  let kept = JSON.stringify({ read: 3, behind: 9, there: 4 });
  Object.defineProperty(globalThis, "localStorage", { configurable: true, writable: true, value: { getItem: () => kept, setItem: (_, v) => { kept = v; } } });
  try { saveSeen(); } finally { Object.defineProperty(globalThis, "localStorage", { configurable: true, writable: true, value: was }); }
  assert.deepEqual(JSON.parse(kept), { read: 5, behind: 9, there: 4 });
});
