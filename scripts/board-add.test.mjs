// The board's Add list: what is in it, what a search finds, how it becomes the right-click menu, and where a new thing lands.
import test from "node:test";
import assert from "node:assert/strict";
import { addGroups, addSections, findAdds, findRows, landing } from "../src/components/Board/addMenu.ts";

const data = {
  chats: [{ id: "old", title: "Release notes", updatedAt: 1 }, { id: "new", title: "", updatedAt: 9 }, ...Array.from({ length: 20 }, (_, i) => ({ id: `c${i}`, title: `Chat ${i}`, updatedAt: 2 }))],
  goals: [{ id: "g", title: "Ship the release", itemsTotal: 5, itemsMerged: 2 }], autos: [], notes: [{ id: "n1", title: "Site visit", audioMs: 2520000, createdAt: 1 }, { id: "n2", title: "Pump sync", audioMs: 0, createdAt: 5 }], projects: [{ id: "p", name: "House", updatedAt: 1 }],
  tabs: [{ id: "@settings:usage", label: "Usage" }], front: { title: "Release notes" },
};
const cards = (g) => g.flatMap((x) => x.cards), keys = (g) => cards(g).map((c) => c.key);

test("every kind of thing is in the list, chats newest first", () => {
  const g = addGroups(data);
  assert.deepEqual(keys(g), ["new-chat", "chat", "goal", "new-auto", "auto", "new-notebook", "notebook", "fill", "window", "w-chats", "w-needs", "w-spend", "w-goals-week", "w-goal", "note", "calc", "graph", "page", "frame"]);
  const rows = (k) => cards(g).find((c) => c.key === k).pick.rows;
  assert.deepEqual([rows("chat")[0].label, rows("chat").length, rows("chat").at(-1).id], ["Untitled chat", 22, "old"]);
  assert.deepEqual(rows("window").map((r) => r.id), ["@ws:terminals", "@ws:browser", "@ws:files", "goal:all", "@settings:automations", "@settings:usage"]);
  assert.equal(rows("goal")[0].hint, "2 of 5");
  assert.deepEqual(rows("notebook").map((r) => [r.id, r.hint]), [["n2", undefined], ["n1", "42 min"]], "recordings, newest first");
});

test("a friend's board takes none of this app's own things; no chat in front, no terminal", () => {
  assert.deepEqual(keys(addGroups({ ...data, joined: true })), ["note", "calc", "graph", "page", "frame"]);
  assert.deepEqual(cards(addGroups({ ...data, front: null, standalone: true, tabs: [] })).find((c) => c.key === "window").pick.rows.map((r) => r.id), ["goal:all"]);
});

test("a list with nothing in it says how to get one, not to drag what isn't there", () => {
  const empty = { ...data, chats: [], goals: [], autos: [], notes: [] }, note = (d, k) => cards(addGroups(d)).find((c) => c.key === k).pick.note;
  for (const [k, way] of [["chat", /^New chat/], ["goal", /Goals in the sidebar/], ["w-goal", /Goals in the sidebar/], ["auto", /^New automation/], ["notebook", /^New notebook/]]) assert.match(note(empty, k), way);
  assert.match(note(data, "chat"), /drag/);
  assert.deepEqual([note(data, "goal"), note(data, "notebook"), note({ ...empty, standalone: true }, "auto")], [undefined, undefined, undefined]);
});

test("a search finds cards by their words and the things inside them by name, in any case and order", () => {
  const g = addGroups(data);
  assert.deepEqual(findAdds(g, " ").rows, []);
  assert.deepEqual(findAdds(g, "RELEASE").rows.map((r) => `${r.card.key} ${r.row.id}`), ["chat old", "goal g", "w-goal g"]);
  assert.deepEqual(keys(findAdds(g, "spend").groups), ["w-spend", "w-goals-week"]);
  assert.deepEqual(findRows([{ id: "a", label: "Release notes" }], "notes rel").length, 1);
  assert.deepEqual(findAdds(g, "zzz"), { groups: [], rows: [] });
});

test("the menu: a group each, a sub-menu for what asks which one, at most twelve in it, and an empty one says so", () => {
  const put = [], m = addSections(addGroups(data), (k, r) => put.push([k, r]));
  assert.deepEqual(m.main.filter((s) => s.k === "title").map((s) => s.text), ["From the app", "Widgets", "Notes, maths and paper"]);
  for (const it of m.main.flatMap((s) => s.items ?? [])) assert.ok(it.run || m.subs[it.sub], it.label);
  assert.equal(m.subs.chat[1].items.length, 12);
  assert.deepEqual(m.subs.auto[1].items.map((i) => [i.label, i.off]), [["No automations yet", true]]);
  m.subs.fill[1].items[1].run(); m.main[1].items[0].run();
  assert.deepEqual(put, [["fill", "p"], ["new-chat", undefined]]);
});

test("where it lands: corner at the click, head under the hand, and in the middle of the view beside what is there", () => {
  const note = (x, y, w, h) => ({ t: "note", x, y, w, h, s: "", bg: "#fff" }), there = [note(0, 0, 400, 300)];
  assert.deepEqual(landing([100.4, 50], [440, 320], "corner", there), [100, 50], "a chosen place is kept, whatever is there");
  assert.deepEqual(landing([100, 50], [440, 320], "grip", there), [-120, 20]);
  assert.deepEqual(landing([100, 50], [40, 20], "grip"), [80, 40], "a small thing is held by its middle");
  assert.deepEqual(landing([0, 0], [200, 100], "middle"), [-100, -50]);
  assert.deepEqual(landing([200, 150], [380, 200], "middle", there), [10, 324], "under it: nearer than past its side");
  const items = [], over = (a, b) => a.x < b.x + b.w && a.x + a.w > b.x && a.y < b.y + b.h && a.y + a.h > b.y;
  for (const [w, h] of [[380, 460], [380, 320], [190, 190], [440, 320], [560, 420], [140, 80], [1560, 900], [320, 200], [190, 190]]) {
    const [x, y] = landing([0, 0], [w, h], "middle", items), it = note(x, y, w, h);
    assert.ok(!items.some((o) => over(o, it)), `${w}x${h} is on nothing`);
    items.push(it);
  }
});

test("a frame or a ring of ink round the middle takes it in; ink across it, or a page full, does not", () => {
  const at = (items) => landing([0, 0], [100, 100], "middle", items), ink = (...p) => ({ t: "stroke", c: "ink", w: 2, p: p.flatMap(([x, y]) => [x, y, 0.5]) });
  assert.deepEqual(at([{ t: "frame", x: -200, y: -200, w: 400, h: 400 }]), [-50, -50]);
  assert.deepEqual(at([ink([-200, 0], [0, -200], [200, 0], [0, 200])]), [-50, -50]);
  assert.notDeepEqual(at([ink([-200, -200], [0, 0], [200, 200])]), [-50, -50]);
  const page = Array.from({ length: 10000 }, (_, i) => ink([(i % 100) * 40 - 2000, Math.floor(i / 100) * 40 - 2000], [(i % 100) * 40 - 1970, Math.floor(i / 100) * 40 - 1970])), t0 = process.cpuUsage(), [, y] = at(page), used = process.cpuUsage(t0);
  assert.ok(y > 1990, "under all of it");
  assert.ok((used.user + used.system) / 1000 < 1000); // work done, not time passed: a busy Mac waits without working
});
