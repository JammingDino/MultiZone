// Tab goes along the panes as they are seen, not in the order Trellis made them (T264).
import test from "node:test";
import assert from "node:assert/strict";
import { nextInPanes } from "../src/lib/paneTab.ts";

globalThis.Node = { DOCUMENT_POSITION_PRECEDING: 2, DOCUMENT_POSITION_FOLLOWING: 4 };
/** A page as nested lists, numbered in document order; `hidden` controls take no place. */
function build(tree, hidden = []) {
  let n = 0; const all = {};
  const make = (name, kids) => {
    const el = { name, at: n++, tabIndex: 0, getClientRects: () => (hidden.includes(name) ? [] : [1]) };
    const inside = kids ? Object.entries(kids).map(([k, v]) => make(k, v)) : [];
    el.end = n;
    el.contains = (o) => o.at >= el.at && o.at < el.end;
    el.compareDocumentPosition = (o) => (o.at > el.at ? 4 : o.at < el.at ? 2 : 0);
    el.querySelectorAll = () => inside.flatMap((c) => (c.leaf ? [c] : c.querySelectorAll()));
    el.leaf = !kids;
    return (all[name] = el);
  };
  const body = make("body", tree);
  globalThis.document = { body, querySelectorAll: () => body.querySelectorAll() };
  return all;
}
// The chat was opened after the Files pane: its contents come last in the page.
const tree = { bar: { layout: 0 }, layer: { sideTabs: { chats: 0 }, side: { row: 0, help: 0 }, chatTabs: { chatTab: 0, share: 0 }, filesTabs: { filesTab: 0 }, files: { file: 0, gone: 0 }, chat: { copy: 0, box: 0 } }, dividers: { divider: 0 } };

test("from the chat's tab into the chat, then the Files pane, then the dividers, and back the same way", () => {
  const el = build(tree, ["gone"]);
  const boxes = ["sideTabs", "side", "chatTabs", "chat", "filesTabs", "files"].map((k) => el[k]);
  const go = (from, back = false) => nextInPanes(el[from], back, el.layer, boxes)?.name ?? null;
  assert.equal(go("chatTab"), null, "inside a pane the browser goes on by itself");
  assert.equal(go("share"), "copy");
  assert.equal(go("box"), "filesTab");
  assert.equal(go("filesTab"), "file");
  assert.equal(go("file"), "divider", "past what is hidden, out of the panes");
  assert.equal(go("divider", true), "file");
  assert.equal(go("filesTab", true), "box");
  assert.equal(go("copy", true), "share");
  assert.equal(go("layout"), "chats");
  assert.equal(go("chats", true), "layout");
});
