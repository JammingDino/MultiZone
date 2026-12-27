// Using the app with no mouse: the places where the focus used to fall to the top of the page, and names
// a screen reader was not given (T224). Source checks: the behaviour itself was checked in a browser.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const src = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8");

test("editing a message: the box has a name, and closing it hands the focus back", () => {
  const s = src("components/Chat/EditComposer.tsx");
  assert.match(s, /aria-label="Edit message"/);
  assert.match(s, /focusBack\(`\[data-msg=.*\[aria-label="Edit"\]`\)/);
});

test("getting a new answer, or resending, leaves the focus in the composer", () => {
  assert.match(src("components/Message/MessageActions.tsx"), /blur\(\);\s*backToComposer\(chatId\);/);
  assert.match(src("components/Message/Message.tsx"), /backToComposer\(chatId\)/);
});

test("renaming in the sidebar by key puts the focus back on the row, and the box has a name", () => {
  assert.match(src("components/Sidebar/rows.tsx"), /aria-label=\{label\}[\s\S]*focusRowAfter\(e\.currentTarget\)/);
  for (const [f, label] of [["ChatList", "Chat name"], ["BoardRow", "Board name"], ["BoardTiles", "Board name"]]) assert.match(src(`components/Sidebar/${f}.tsx`), new RegExp(`<TitleInput [^>]*label="${label}"`), f);
});

test("an approval that takes the composer's place gets the focus on its card, not on Approve", () => {
  const s = src("components/Chat/ChatPanel.tsx");
  assert.match(s, /const question = `\$\{askTitle\(toolName, toolArguments, [^}]*\}\?`/);
  assert.match(s, /role="group" aria-label=\{question\} tabIndex=\{-1\}/);
  assert.match(s, /focusBack\(`\[\$\{APPROVAL_ATTR\}="\$\{approvalKey\}"\]`\)/);
  assert.doesNotMatch(s, /autoFocus[^>]*>\s*(<[^>]*>\s*)?Approve/);
});

test("a sidebar row says its state by name, not only by an icon", () => {
  const s = src("components/Sidebar/ChatList.tsx");
  // These three are the row's own wait, or that of one folded under it.
  for (const [mark, name] of [["awaitingApproval", "Waiting for your approval"], ["asked", "Waiting for your answer"], ["limitWaits", "Waiting for the plan limit"]]) {
    assert.ok(s.includes(`aria-label={${mark}} title={${mark}}`), mark);
    assert.match(s, new RegExp(`${mark}=\\{.{0,60}"${name}" : .{0,100}"A chat folded under this one is waiting for `), name);
  }
  assert.match(s, /asked=\{.{0,200}"A plan is waiting for you" : .{0,200}"A plan in a chat folded under this one/);
  for (const name of ["Locked", "Working", "Cut off when MultiZone closed"]) assert.match(s, new RegExp(`aria-label=.{0,60}${name}`), name);
});

test("the waiting bar: named buttons, and answering one keeps the focus", () => {
  const s = src("components/Remote/ApprovalQueue.tsx");
  assert.match(s, /aria-expanded=\{expanded\}/);
  assert.match(s, /focusBack\('\[data-approval-queue\] button:not\(\[aria-label\^="Approve"\]\), textarea\[data-composer\]'\)/);
});

test("a board item picked with . or , is said by kind and words", async () => {
  const { itemWords } = await import("../src/lib/board.ts");
  assert.equal(itemWords({ t: "note", s: "milk\n and eggs" }), "sticky note: milk and eggs");
  assert.equal(itemWords({ t: "shape", k: "ellipse" }), "ellipse");
  assert.equal(itemWords({ t: "chat" }, "Trip plan"), "chat card: Trip plan");
  assert.equal(itemWords({ t: "stroke", s: undefined }), "drawing");
  const tab = src("components/Board/BoardTab.tsx");
  assert.match(tab, /e\.key === "\." \|\| e\.key === ","/);
  assert.match(tab, /role="status" className="sr-only" data-board-said/);
});

test("automations: Run now is said, history says it is open, the folder box has its own name", () => {
  const s = src("components/Settings/tabs/AutomationsTab.tsx");
  assert.match(s, /role="status" className="sr-only">\{started\}/);
  assert.match(s, /history\?\.id === t\.id \? "Hide run history" : "Run history"/);
  assert.match(src("components/Settings/AutomationSource.tsx"), /aria-label="Folder"/);
});

test("goal folder boxes are named by their label, not by the Choose button beside them", () => {
  const s = src("components/Goals/GoalTab.tsx");
  for (const n of ["Git folder", "Folder to work on (optional)"]) assert.ok(s.includes(`aria-label="${n}"`), n);
});

test("a dialog opened from a menu gives the focus back to what opened the menu", () => {
  assert.match(src("lib/useDialogFocus.ts"), /menuOpeners\.get\(menu\)/);
  assert.match(src("components/common/Popover.tsx"), /menuOpeners\.set\(surfaceRef\.current, opener\)/);
});
