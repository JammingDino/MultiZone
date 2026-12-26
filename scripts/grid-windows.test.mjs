// Windows on a board (The Grid, step 7): which tabs can be a window, which become real when the view is still (never more
// than gridLiveWindows with the chats in use), and that no window's tab, chat or file goes out in a picture, the board's text
// or a save. The server's half (guests, joined apps, older apps' saves, agents) is in src-tauri's remote/share.rs,
// remote/joined.rs and commands/boards.rs tests.
import test from "node:test";
import assert from "node:assert/strict";
import { pictureItems, ripen, windowChat, windowOf, winPicturesToDrop } from "../src/lib/gridCards.ts";
import { cleanItems, eraseAt, itemsText } from "../src/lib/board.ts";

test("any tab but a board, home, the sidebar, Settings and a chat can be a window", () => {
  assert.deepEqual(windowOf("@ws:terminals"), { kind: "section", name: "Terminal", section: "terminals" });
  assert.equal(windowOf("@ws:browser")?.name, "Browser");
  assert.equal(windowOf("@ws:files")?.name, "Files");
  assert.equal(windowOf("goal:g1")?.kind, "goal");
  assert.equal(windowOf("goal:all")?.kind, "goals");
  assert.equal(windowOf("@settings:automations")?.name, "Automations");
  assert.equal(windowOf("/Users/me/notes.md")?.name, "notes.md");
  assert.equal(windowOf("C:\\work\\plan.txt")?.name, "plan.txt");
  for (const t of ["board:b1", "@home", "@sidebar", "@settings", "@settings:secrets", "chat:c1", "@ws:nothing", "goal:", "notes.md", ""]) assert.equal(windowOf(t), null, t);
  assert.equal(windowChat({ tab: "@ws:terminals", chat: "c1" }), "c1", "a section is its chat's, locked with it");
  assert.equal(windowChat({ tab: "plan:c2" }), "c2");
  assert.equal(windowChat({ tab: "goal:g1", chat: "c1" }), null);
});

test("windows' pictures: an open board's stay, a locked or deleted chat's go at once, the rest go oldest first past the limit (T340)", () => {
  const pics = new Map([["shown", 1], ["old", 2], ["newer", 4], ["again", 3], ["locked", 5]].map(([k, at]) => [k, { at, parts: 5_000 }]));
  assert.deepEqual(winPicturesToDrop(pics, new Set(["shown", "locked"]), (k) => k === "locked"), ["locked", "old"], "the two seen last fit, and nothing on an open board is drawn again for it");
  assert.deepEqual(winPicturesToDrop(new Map([["a", { at: 1, parts: 5_000 }]]), new Set(), () => false), [], "under the limit nothing goes");
});

const live = (key, shown) => ({ key, shown });

test("windows in sight at reading size become real in the places left, nearest first", () => {
  assert.deepEqual(ripen([], null, ["a", "b", "c", "d", "e"], 4), { add: ["a", "b", "c", "d"], drop: [] }, "never more than four");
  const chat = live("chat", true);
  assert.deepEqual(ripen([chat], chat, ["a", "b", "c", "d"], 4), { add: ["a", "b", "c"], drop: [] }, "the chat you are in keeps its place");
  const far = live("far", false), older = live("older", false);
  const r = ripen([chat, far, older], chat, ["a", "b"], 4);
  assert.deepEqual(r.add, ["a", "b"]);
  assert.deepEqual(r.drop, [older], "one out of sight makes room, the longest unused first");
  const shown = [live("a", true), live("b", true), live("c", true), live("d", true)];
  assert.deepEqual(ripen(shown, null, ["a", "b", "c", "d", "e"], 4), { add: [], drop: [] }, "four real and in sight: the rest stay pictures");
  assert.deepEqual(ripen([live("a", true)], null, ["a"], 4), { add: [], drop: [] }, "a real one isn't made twice");
});

test("a window keeps its tab through a save, but never goes out in a picture or the board's text", () => {
  const win = { t: "window", tab: "@ws:terminals", chat: "secret-chat", x: 0, y: 0, w: 560, h: 420 };
  const file = { t: "window", tab: "/Users/me/secret-plans.md", x: 600, y: 0, w: 560, h: 420 };
  assert.deepEqual(cleanItems([win, file]), [win, file]);
  assert.deepEqual(cleanItems([{ t: "window", tab: "@ws:new-kind", x: 0, y: 0, w: 10, h: 10 }]).length, 1, "a tab from a newer app is kept, and says so");
  assert.equal(cleanItems([{ t: "window", x: 0, y: 0, w: 10, h: 10 }]).length, 0, "no tab, no window");
  const out = JSON.stringify([pictureItems([win, file]), itemsText([win, file])]);
  assert.ok(!out.includes("secret") && !out.includes("terminals"), out);
  assert.equal(eraseAt([win], 10, 10, 20).length, 1, "the eraser leaves it (Delete takes it off)");
});
