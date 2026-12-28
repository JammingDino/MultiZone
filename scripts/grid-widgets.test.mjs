// Widgets on a board (The Grid, step 7): which chats a list widget shows, today's spend, and that nothing a widget lists goes
// out in a picture, the board's text or a save from an app that doesn't know a widget's kind. The server's half (guests,
// joined apps, older apps' saves) is in src-tauri's remote/share.rs and commands/boards.rs tests.
import test from "node:test";
import assert from "node:assert/strict";
import { localDay, pictureItems, sameWidgets, spendToday, stateGroup, widgetRows, widgetTitle } from "../src/lib/gridCards.ts";
import { cleanItems, eraseAt, itemsText } from "../src/lib/board.ts";

const row = (id, over = {}) => ({ id, title: id, zoneId: "z1", projectId: null, updatedAt: 1, state: "idle", word: "Idle", ...over });
const chats = [
  row("Thesis draft", { projectId: "p1", updatedAt: 5 }),
  row("Thesis figures", { projectId: "p1", state: "working", updatedAt: 2 }),
  row("Shopping list", { zoneId: "z2", state: "needs", updatedAt: 3 }),
  row("Old thesis notes", { state: "done", updatedAt: 4 }),
  row("Gone", { state: "gone" }),
  row("Locked thesis", { state: "locked" }),
  row("", { id: "p", state: "private" }),
];
const ids = (l) => l.map((c) => c.id);

test("a list widget: those that need you first, then those working, then the rest, newest first", () => {
  assert.deepEqual(ids(widgetRows(undefined, chats)), ["Shopping list", "Thesis figures", "Thesis draft", "Old thesis notes"], "deleted, locked and private chats never show");
});

test("it filters by zone, project, state and every word of the name, in any case", () => {
  assert.deepEqual(ids(widgetRows({ project: "p1" }, chats)), ["Thesis figures", "Thesis draft"]);
  assert.deepEqual(ids(widgetRows({ zone: "z2" }, chats)), ["Shopping list"]);
  assert.deepEqual(ids(widgetRows({ state: "working" }, chats)), ["Thesis figures"]);
  assert.deepEqual(ids(widgetRows({ state: "needs" }, chats)), ["Shopping list"]);
  assert.deepEqual(ids(widgetRows({ state: "done" }, chats)), ["Thesis draft", "Old thesis notes"], "done: finished or idle");
  assert.deepEqual(ids(widgetRows({ q: "THESIS  dr" }, chats)), ["Thesis draft"]);
  assert.deepEqual(ids(widgetRows({ q: "thesis", state: "done", zone: "z1" }, chats)), ["Thesis draft", "Old thesis notes"]);
  assert.deepEqual(ids(widgetRows({ q: "nothing" }, chats)), []);
  assert.equal(widgetRows({ q: "locked" }, chats).length, 0, "a locked chat's name stays behind its lock");
  assert.deepEqual([stateGroup("failed"), stateGroup("finished"), stateGroup("gone")], ["done", "done", null]);
});

test("its name says what it shows", () => {
  assert.equal(widgetTitle({ kind: "chats" }), "Chats");
  assert.equal(widgetTitle({ kind: "chats", filter: { state: "working", q: "thesis" } }, { project: "PhD" }), 'Working in PhD with "thesis"');
  assert.equal(widgetTitle({ kind: "needs" }), "Needs you");
  assert.equal(widgetTitle({ kind: "spend" }), "Today's spend");
  assert.equal(widgetTitle({ kind: "goal", filter: { goal: "g" } }, { goal: "Ship it" }), "Ship it");
  assert.equal(widgetTitle({ kind: "calendar" }), "Widget");
});

test("today's spend adds up today's days only, by zone", () => {
  const d = (day, zoneName, cost, requests = 1) => ({ day, zoneName, cost, requests, providerId: "p", providerName: null, zoneId: "z", model: "m", inputTokens: 0, cachedInputTokens: 0, cacheWriteTokens: 0, cacheWrite1hTokens: 0, outputTokens: 0, costSource: cost == null ? null : "price" });
  const s = spendToday([d("2026-12-19", "Coder", 1.5, 3), d("2026-12-19", "Coder", 0.25), d("2026-12-19", "Writer", 0.5), d("2026-12-19", null, null, 2), d("2026-12-18", "Coder", 9)], "2026-12-19");
  assert.equal(s.total, 2.25);
  assert.equal(s.requests, 7);
  assert.equal(s.priced, true);
  assert.equal(s.part, true, "two requests had no price: the total reads with a +");
  assert.deepEqual(s.zones, [{ name: "Coder", cost: 1.75 }, { name: "Writer", cost: 0.5 }]);
  assert.equal(spendToday([d("2026-12-19", "x", null)], "2026-12-19").priced, false, "unpriced requests: no dollar figure to show");
  const free = spendToday([d("2026-12-19", "Home", 0)], "2026-12-19");
  assert.deepEqual([free.priced, free.part, free.total], [true, false, 0], "a model of your own costs $0.00");
  assert.equal(spendToday([d("2026-12-19", "Home", 0), d("2026-12-19", "x", null)], "2026-12-19").priced, false, "free and not known: not known");
  assert.equal(localDay(new Date(2026, 0, 5)), "2026-01-05");
});

const widget = { t: "widget", kind: "chats", filter: { project: "p-secret", q: "secret words" }, x: 10, y: 20, w: 380, h: 460, u: "w1" };

test("a widget never goes out in a picture or the board's text: an empty private box", () => {
  const out = pictureItems([widget, { t: "note", x: 0, y: 0, w: 1, h: 1, s: "hi", bg: "#fff" }]);
  assert.deepEqual(out[0], { t: "chat", chat: "", x: 10, y: 20, w: 380, h: 460 });
  assert.ok(!JSON.stringify(out).includes("secret"));
  const text = itemsText([widget]);
  assert.ok(text.includes("widget at 10,20") && !text.includes("secret"), text);
});

test("a widget is kept whatever its kind or filter, so one from a newer app survives this app's saves", () => {
  assert.equal(cleanItems([widget]).length, 1);
  assert.equal(cleanItems([{ ...widget, kind: "calendar", filter: { week: 2 } }]).length, 1, "a kind this app doesn't know stays");
  assert.equal(cleanItems([{ ...widget, kind: 3 }, { ...widget, w: 0 }, { ...widget, filter: [] }]).length, 0);
  assert.equal(eraseAt([widget], 20, 30, 10).length, 1, "the eraser doesn't rub a widget out");
});

test("a list keeps its own box and words when another is put in front, taken off or moved (T287)", () => {
  const list = (x, q, kind = "chats") => ({ t: "widget", kind, x, y: 0, w: 380, h: 460, ...(q && { filter: { q } }) });
  const a = list(0), b = list(420), own = (was, now) => sameWidgets(was, now).map(([i, w]) => [i, now.indexOf(w)]).sort();
  assert.deepEqual(own([a, b], [list(840), a, b]), [[0, 1], [1, 2]], "one put in front");
  assert.deepEqual(own([a, b], [b]), [[1, 0]], "the first taken off");
  assert.deepEqual(own([a, b], structuredClone([b, a])), [[0, 1], [1, 0]], "read again from the app, in another order");
  assert.deepEqual(own([a, b], [list(0, "echo"), structuredClone(b)]), [[0, 0], [1, 1]], "its filter changed");
  assert.deepEqual(own([list(0, "echo"), b], [list(99, "echo"), structuredClone(b)]), [[0, 0], [1, 1]], "moved");
  assert.deepEqual(own([a], [list(0, "", "needs")]), [], "another kind in its place is another one");
});
