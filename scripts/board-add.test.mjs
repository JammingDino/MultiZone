// The board's Add list: what is in it, what a search finds, how it becomes the right-click menu, and where a new thing lands.
import test from "node:test";
import assert from "node:assert/strict";
import { addGroups, addSections, findAdds, findRows, landing } from "../src/components/Board/addMenu.ts";

const data = {
  chats: [{ id: "old", title: "Release notes", updatedAt: 1 }, { id: "new", title: "", updatedAt: 9 }, ...Array.from({ length: 20 }, (_, i) => ({ id: `c${i}`, title: `Chat ${i}`, updatedAt: 2 }))],
  goals: [{ id: "g", title: "Ship the release", itemsTotal: 5, itemsMerged: 2 }], autos: [], projects: [{ id: "p", name: "House", updatedAt: 1 }],
  tabs: [{ id: "@settings:usage", label: "Usage" }], front: { title: "Release notes" },
};
const cards = (g) => g.flatMap((x) => x.cards), keys = (g) => cards(g).map((c) => c.key);

test("every kind of thing is in the list, chats newest first", () => {
  const g = addGroups(data);
  assert.deepEqual(keys(g), ["new-chat", "chat", "goal", "auto", "fill", "window", "w-chats", "w-needs", "w-spend", "w-goals-week", "w-goal", "note", "calc", "graph", "page", "frame"]);
  const rows = (k) => cards(g).find((c) => c.key === k).pick.rows;
  assert.deepEqual([rows("chat")[0].label, rows("chat").length, rows("chat").at(-1).id], ["Untitled chat", 22, "old"]);
  assert.deepEqual(rows("window").map((r) => r.id), ["@ws:terminals", "@ws:browser", "@ws:files", "goal:all", "@settings:automations", "@settings:usage"]);
  assert.equal(rows("goal")[0].hint, "2 of 5");
});

test("a friend's board takes none of this app's own things; no chat in front, no terminal", () => {
  assert.deepEqual(keys(addGroups({ ...data, joined: true })), ["note", "calc", "graph", "page", "frame"]);
  assert.deepEqual(cards(addGroups({ ...data, front: null, standalone: true, tabs: [] })).find((c) => c.key === "window").pick.rows.map((r) => r.id), ["goal:all"]);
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

test("where it lands: corner at the click, head under the hand, middle of the view, and never exactly on the last one", () => {
  assert.deepEqual(landing([100.4, 50], [440, 320], "corner"), [100, 50]);
  assert.deepEqual(landing([100, 50], [440, 320], "grip"), [-120, 20]);
  assert.deepEqual(landing([100, 50], [40, 20], "grip"), [80, 40], "a small thing is held by its middle");
  const at = landing([0, 0], [200, 100], "middle");
  assert.deepEqual(at, [-100, -50]);
  assert.deepEqual(landing([0, 0], [200, 100], "middle", [{ x: -100, y: -50 }, { x: -76, y: -26 }, { t: "stroke" }]), [-52, -2]);
});
