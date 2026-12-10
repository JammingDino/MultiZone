// A board sent to a chat: the model-only note and picture it becomes, how the chat reads them back, and where the panes go.
import test from "node:test";
import assert from "node:assert/strict";
import { boardPending, boardParts, parseFileAttachments, zoneHasBoards } from "../src/lib/attachmentParts.ts";
import { initialLayout, openTab, showBeside, chatTab, boardTab, groupOf, isShowing, allGroups } from "../src/lib/tabLayout.ts";

globalThis.crypto ??= { randomUUID: () => "id" };
const ref = { id: "b1", title: "Floor plan", page: 2, pages: 3, selection: true };

test("with the boards tools the model gets a picture and a pointer to board_read, no board text", () => {
  const parts = boardParts(boardPending(ref, "data:image/png;base64,AA", true));
  assert.deepEqual(parts.map((p) => p.type), ["hidden_text", "hidden_image"]);
  assert.match(parts[0].text, /board_read with board_id b1/);
  assert.match(parts[0].text, /page 2 of 3, the part the user selected/);
  assert.doesNotMatch(parts[0].text, /```/);
});

test("without them the board's text rides along, hidden", () => {
  const parts = boardParts(boardPending(ref, "data:image/png;base64,AA", false, "#1 note: hello"));
  assert.match(parts[0].text, /```\n#1 note: hello\n```/);
  assert.doesNotMatch(parts[0].text, /board_read/);
  assert.ok(parts.every((p) => p.type.startsWith("hidden_")), "nothing here is shown as text in the chat");
});

test("the chat reads a board back as one card, whichever note it carries", () => {
  for (const tools of [true, false]) {
    const parts = boardParts(boardPending(ref, "data:image/png;base64,AA", tools, "x"));
    const got = parseFileAttachments([{ type: "text", text: "look" }, ...parts.map((p) => (p.type === "hidden_image" ? { type: "hidden_image", image_url: { url: p.data_url } } : p))]);
    assert.equal(got.length, 1);
    assert.equal(got[0].mode, "board");
    assert.deepEqual(got[0].board, ref);
    assert.equal(got[0].image, "data:image/png;base64,AA");
    assert.equal(got[0].fileName, "Floor plan");
  }
});

test("a note sent without a picture (over the API) is still a card", () => {
  const note = boardParts(boardPending(ref, "", true))[0];
  const got = parseFileAttachments([note]);
  assert.equal(got[0].mode, "board");
  assert.equal(got[0].image, "");
});

test("a zone has the boards tools when its list says so", () => {
  assert.equal(zoneHasBoards('["read","boards"]'), true);
  assert.equal(zoneHasBoards('["read"]'), false);
  assert.equal(zoneHasBoards("nonsense"), false);
  assert.equal(zoneHasBoards(undefined), false);
});

test("the chat opens beside the board, which stays put; a chat already showing is left alone", () => {
  const B = boardTab("b1"), C = chatTab("c1");
  const alone = openTab(initialLayout(), B);
  const split = showBeside(alone, C, B);
  const gb = groupOf(split, B), gc = groupOf(split, C);
  assert.notEqual(gb.id, gc.id);
  assert.ok(isShowing(split, B) && isShowing(split, C), "both on screen");

  // Chat open in another pane, hidden behind another tab: brought forward, board not moved.
  const open = openTab(openTab(split, chatTab("c2")), B);
  const again = showBeside(open, C, B);
  assert.equal(groupOf(again, B).id, gb.id);
  assert.ok(isShowing(again, C) && isShowing(again, B));
  assert.equal(allGroups(again).length, allGroups(open).length, "no new pane");

  // Both tabs in one pane: the chat splits out.
  const same = openTab(openTab(initialLayout(), C), B);
  const apart = showBeside(same, C, B);
  assert.ok(isShowing(apart, B) && isShowing(apart, C));
});
