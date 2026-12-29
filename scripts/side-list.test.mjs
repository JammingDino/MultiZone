// What the sidebar lists: grouping, order, times, and holding still under the pointer (src/lib/sideList.ts).
import test from "node:test";
import assert from "node:assert/strict";
import { thumbBox, tileNote } from "../src/lib/thumbBox.ts";
import { byProject, chatTree, holdStill, mix, pinsFirst, projectOpen, projectTree, projectSections, recentSections, shortTime, under } from "../src/lib/sideList.ts";
import { whenWord } from "../src/lib/gridCards.ts";

const at = (d, h = 12, m = 0) => new Date(2026, 11, d, h, m).getTime(); // December 2026: the 21st is a Monday
const NOW = at(23, 14); // Wednesday
const chat = (id, updatedAt, more = {}) => ({ id, title: id, updatedAt, projectId: null, parentChatId: null, ...more });
const board = (id, updatedAt, more = {}) => ({ id, title: id, updatedAt, projectId: null, ...more });
const keys = (sections) => sections.map((s) => [s.id, ...s.rows.map((r) => r.key.split(":")[1])]);

test("Recent: chats and boards together, newest first, under Pinned, Today, This week and Earlier", () => {
  const rows = mix([chat("old", at(18)), chat("mon", at(21, 0, 0)), chat("sun", at(20, 23, 59)), chat("now", at(23, 9)), chat("kept", at(1), { pinnedAt: 5 })], [board("plan", at(23, 10)), board("kept2", at(2), { pinnedAt: 9 })]);
  assert.deepEqual(keys(recentSections(rows, NOW)), [["pinned", "kept2", "kept"], ["today", "plan", "now"], ["week", "mon"], ["earlier", "sun", "old"]]);
  assert.deepEqual(keys(recentSections([], NOW)), []);
});

test("a board renamed since it was drawn on keeps its place and its time; one from an app that doesn't say goes by its last change", () => {
  const rows = mix([chat("mid", 6)], [board("renamed", 9, { drawnAt: 3 }), board("drawn", 8, { drawnAt: 8 }), board("older app", 7)]);
  assert.deepEqual(rows.map((r) => [r.key.split(":")[1], r.at]), [["drawn", 8], ["older app", 7], ["mid", 6], ["renamed", 3]]);
});

test("Boards and each project: a pin goes to the top there too, the rest keep their order", () => {
  const rows = pinsFirst(mix([chat("new", 9), chat("kept", 2, { pinnedAt: 5 }), chat("mid", 6)], [board("plan", 4, { pinnedAt: 7 }), board("old", 1)]));
  assert.deepEqual(rows.map((r) => r.key.split(":")[1]), ["plan", "kept", "new", "mid", "old"]);
});

test("a week starts on Monday, and yesterday is still this week on one", () => {
  const monday = at(21, 9);
  assert.deepEqual(keys(recentSections(mix([chat("sun", at(20)), chat("sat", at(19))], []), monday)), [["week", "sun"], ["earlier", "sat"]]);
});

test("a time ahead of this computer's clock is today's, never a day that has not come", () => {
  assert.deepEqual(keys(recentSections(mix([chat("ahead", at(24, 3))], []), NOW)), [["today", "ahead"]]);
});

test("one style of time: the clock today, the weekday this week, the date before that, with its year when it is another", () => {
  assert.match(shortTime(at(23, 9, 40), NOW), /^0?9.40/);
  assert.equal(shortTime(at(22), NOW), new Intl.DateTimeFormat(undefined, { weekday: "short" }).format(at(22)));
  assert.match(shortTime(at(18), NOW), /18/);
  assert.doesNotMatch(shortTime(at(18), NOW), /2026/);
  assert.match(shortTime(new Date(2025, 11, 18).getTime(), NOW), /2025/);
});

test("branches and sub-agents hang under their chat; one whose chat is not listed, or that is pinned, stands by itself", () => {
  const list = [chat("a", 9), chat("b", 8, { parentChatId: "a" }), chat("c", 7, { parentChatId: "gone" }), chat("d", 6, { parentChatId: "a", pinnedAt: 1 })];
  const recent = chatTree(list, true);
  assert.deepEqual(recent.roots.map((c) => c.id), ["a", "c", "d"]);
  assert.deepEqual(recent.kids.a.map((c) => c.id), ["b"]);
  assert.deepEqual(chatTree(list).roots.map((c) => c.id), ["a", "c"]);
});

test("projects by last use, a board counting as use, an unused one by when it was made", () => {
  const p = (id, createdAt) => ({ id, name: id, createdAt });
  const rows = byProject(mix([chat("x", 50, { projectId: "one" }), chat("y", 10)], [board("z", 70, { projectId: "two" })]));
  assert.deepEqual(keys(projectSections([p("one", 1), p("new", 60), p("two", 2)], rows)), [["two", "z"], ["new"], ["one", "x"]]);
  assert.deepEqual(rows.get("").map((r) => r.key), ["chat:y"]);
});

test("only the current project is open, until the user folds it or opens another", () => {
  const none = new Set();
  assert.equal(projectOpen("a", "a", none, none), true);
  assert.equal(projectOpen("b", "a", none, none), false);
  assert.equal(projectOpen("a", "a", none, new Set(["a"])), false);
  assert.equal(projectOpen("b", "a", new Set(["b"]), none), true);
});

test("under the pointer nothing moves: rows keep their places and say what is new, new ones wait, deleted ones go", () => {
  const before = recentSections(mix([chat("a", at(23, 9)), chat("b", at(23, 8)), chat("c", at(22))], []), NOW);
  const after = recentSections(mix([chat("c", at(23, 13), { title: "renamed" }), chat("new", at(23, 12)), chat("a", at(23, 9))], []), NOW);
  const held = holdStill(before, after);
  assert.deepEqual(keys(held), [["today", "a"], ["week", "c"]]);
  assert.equal(held[1].rows[0].chat.title, "renamed");
  assert.equal(held[1].rows[0].at, at(23, 13));
});

test("the same order is the new list itself, and a pin or a move the user made shows at once", () => {
  const list = [chat("a", at(23, 9)), chat("b", at(23, 8))];
  const before = recentSections(mix(list, []), NOW);
  const same = recentSections(mix(list.map((c) => ({ ...c, title: "t" })), []), NOW);
  assert.equal(holdStill(before, same), same);
  const pinned = recentSections(mix([list[0], { ...list[1], pinnedAt: 3 }], []), NOW);
  assert.equal(holdStill(before, pinned), pinned);
  const moved = recentSections(mix([list[1], { ...list[0], updatedAt: 1, projectId: "p" }], []), NOW);
  assert.equal(holdStill(before, moved), moved);
});

test("the app opens with the pointer over the list: chats, then boards, then projects show as they are read", () => {
  const chats = [chat("a", at(23, 9)), chat("b", at(23, 8), { projectId: "p" })], boards = [board("plan", at(23, 10))];
  const first = recentSections(mix(chats, []), NOW), both = recentSections(mix(chats, boards), NOW);
  assert.equal(holdStill([], first), first);
  assert.equal(holdStill(first, both), both);
  const loose = [{ id: "", rows: mix(chats, []) }], filed = [{ id: "p", rows: mix([chats[1]], []) }, { id: "", rows: mix([chats[0]], []) }];
  assert.equal(holdStill(loose, filed), filed);
  assert.deepEqual(keys(holdStill(both, recentSections(mix(chats, [...boards, board("next", at(23, 11))]), NOW))), [["today", "plan", "a", "b"]], "one more board waits");
});

test("an empty project keeps its row while held, and a deleted one goes", () => {
  const before = [{ id: "p", rows: [] }, { id: "q", rows: [] }];
  assert.deepEqual(keys(holdStill(before, [{ id: "new", rows: [] }, { id: "q", rows: [] }])), [["q"]]);
});

test("a board's small picture: all of it in the middle, and the start of a very long one", () => {
  const near = (a, b) => Math.abs(a - b) < 1e-6;
  for (const b of [[0, 0, 1000, 200], [0, 0, 300, 450], [-50, -50, 50, 50]]) {
    const [x0, y0, x1, y1] = thumbBox(b);
    assert.ok(near((x1 - x0) / (y1 - y0), 133 / 74), "the tile's shape");
    assert.ok(x0 < b[0] && x1 > b[2] && y0 < b[1] && y1 > b[3], "all of it, with a margin");
    assert.ok(near(b[0] - x0, x1 - b[2]) && near(b[1] - y0, y1 - b[3]), "in the middle");
  }
  const [x0, y0, x1, y1] = thumbBox([0, 0, 400, 20000]);
  assert.ok(y0 < 0 && y1 < 5000 && x0 < 0 && x1 > 400, "its top");
});

test("a meeting notebook in a small picture: who spoke in their colours, the write-up's lines once there is one, all inside its card", () => {
  const c = { note: "#111111", noteMute: "#999999", speakers: [{ fill: "#aa0000" }, { fill: "#00aa00" }] };
  for (const [w, h] of [[300, 128], [400, 500], [340, 262], [300, 40]]) {
    const it = { t: "notebook", notebook: "n", x: 10, y: 20, w, h, keep: { title: "Pump", strip: [...Array(48).fill(0), ...Array(48).fill(1)], summary: "Done." } };
    const all = tileNote(it, c), colours = all.map((s) => s.c);
    for (const s of all) assert.ok(s.x1 >= 10 && s.x2 <= 10 + w && s.y1 >= 20 && s.y2 <= 20 + h, `${w} by ${h}: ${JSON.stringify(s)}`);
    assert.equal(colours.includes("#aa0000") && colours.includes("#00aa00"), h > 100);
    assert.ok(tileNote({ ...it, keep: undefined }, c).every((s) => s.c === "#999999"), "nothing said yet: no colours");
  }
});

test("a row with its sub-agents folded knows of one below, at any depth, that waits", () => {
  const { kids } = chatTree([chat("lead", 9), chat("helper", 8, { parentChatId: "lead" }), chat("deep", 7, { parentChatId: "helper" }), chat("other", 6)]);
  const waits = (id, ...ids) => under(kids, id, (k) => ids.includes(k));
  assert.equal(waits("lead", "deep"), true);
  assert.equal(waits("lead", "helper"), true);
  assert.equal(waits("helper", "deep"), true);
  assert.equal(waits("lead", "lead", "other"), false);
  assert.equal(waits("lead"), false, "answered");
  assert.equal(waits("other", "deep"), false);
});

test("in Projects a sub-agent's chat left behind hangs under its chat; your own branch stays where it is", () => {
  const chat = (id, projectId, parentChatId = null, initiatedByZoneId = null) => ({ id, projectId, parentChatId, initiatedByZoneId });
  const { roots, kids } = projectTree([chat("lead", "p"), chat("worker", null, "lead", "z"), chat("helper", null, "worker", "z"), chat("branch", null, "lead")]);
  assert.deepEqual(roots.map((c) => c.id).sort(), ["branch", "lead"]);
  assert.deepEqual([kids.lead.map((c) => c.id), kids.worker.map((c) => c.id)], [["worker"], ["helper"]]);
});

test("the app left open on a journey: a time is the wall clock's where it is now, not where the app was started", () => {
  const zone = process.env.TZ, t = Date.UTC(2026, 11, 23, 9, 5);
  try {
    process.env.TZ = "Pacific/Auckland";
    assert.match(shortTime(t, t + 60_000), /10.05/);
    assert.match(whenWord(t, new Date(t + 60_000)), /10.05/);
    process.env.TZ = "Europe/London";
    assert.match(shortTime(t, t + 60_000), /9.05/);
    assert.match(whenWord(t, new Date(t + 60_000)), /09.05/);
  } finally { if (zone === undefined) delete process.env.TZ; else process.env.TZ = zone; }
});
