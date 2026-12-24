// Found by using the joined app for a day (T313). Source checks: each was seen, and seen fixed, in a browser.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { keptOutputOf } from "../src/lib/tabLayout.ts";

const src = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8");

test("a step typed in the plan panel is saved when its fields are left, so the strip's Approve runs it", () => {
  const review = src("components/Chat/PlanReview.tsx");
  assert.match(review, /if \(\(editingId && typing\) \|\| JSON/);
  assert.match(review, /onFocus=\{\(\) => onTyping\(true\)\} onBlur=\{\(\) => onTyping\(false\)\}/);
  assert.equal(review.match(/onTyping=\{setTyping\}/g)?.length, 2);
});

test("a result cut before it reached the page offers the kept file, not a tab that has only the end too", () => {
  const terminal = src("components/Message/visuals/TerminalVisual.tsx");
  for (const s of ["stdout", "stderr"]) assert.ok(terminal.includes(`kept={str(result.${s}_file)}`));
  assert.match(terminal, /kept \? \([\s\S]*?openSource\(kept\)/);
});

test("history reads the files again as it opens, and what an undo left as found stays in sight", () => {
  assert.match(src("components/Message/MessageActions.tsx"), /if \(!open\) void loadCheckpoints\(chatId\)/);
  assert.match(src("styles.css"), /\.msg-actions:has\(\[data-note\]\)/);
});

test("the plan panel shows the newest plan, the one that runs, not an older one left paused", () => {
  assert.match(src("components/Chat/TaskPanel.tsx"), /const root = stripPlan\(null, plans, chatId, false\) \?\? live\[0\];/);
});

test("a page opened mid-answer says a command runs, not that the model has yet to start", () => {
  assert.match(src("components/Message/StatusLine.tsx"), /firstTokenAt === null && streaming\.phase !== "tool_running"/);
});

test("a plot or diagram still being written is not called a mistake", () => {
  assert.match(src("components/Renderers/Markdown.tsx"), /<StillWriting\.Provider value=\{passing\}>/);
  assert.match(src("components/Renderers/StreamingMarkdown.tsx"), /a\.passing === b\.passing/, "and it is, once the answer ends there");
  assert.match(src("components/Renderers/MathPlotBlock.tsx"), /\{msg && !writing && \(/);
  assert.match(src("components/Renderers/MermaidBlock.tsx"), /if \(error && !writing\)/);
});

test("a locked chat's kept output and side panel close with it, and a deleted chat's go", () => {
  assert.equal(keptOutputOf("C:\\Users\\a\\multizone-chat-outputs\\c1\\out-1.txt"), "c1");
  assert.equal(keptOutputOf("/a/multizone-chat-outputs/c1/out-1.txt"), "c1");
  assert.equal(keptOutputOf("/a/garden/out-1.txt"), null);
  assert.match(src("components/Chat/ChatPanel.tsx"), /if \(keptFor\) return <LockGate chatId=\{keptFor\}>/);
  assert.match(src("components/Workspace/WorkspacePanel.tsx"), /if \(locked && section !== "study"\)/);
  assert.match(src("store/app.ts"), /chatOf\(t\) \?\? planOf\(t\) \?\? keptOutputOf\(t\)/);
});

test("an answer beside another zone's shows what it changed, with its Undo, as one alone does", () => {
  const card = src("components/Message/Message.tsx").split("function ParticipantCard(")[1];
  for (const part of ["StoppedMark ids", "RecalledMemories chatId={chatId} messageIds", "TurnChanges chatId={chatId} messageIds", "ReviewCard chatId={chatId} messageIds"])
    assert.ok(card.includes(`<${part}={messageIds} />`), part);
  assert.match(card, /<StackTrace /);
});

test("a research card opened while the run moves on keeps the newer state, not the list's", () => {
  assert.match(src("components/Chat/ResearchStrip.tsx"), /onStream\([\s\S]*?listResearch\(chatId\)[\s\S]*?cur\.find\(\(c\) => c\.id === r\.id\) \?\? r/);
});

test("Find in a PDF longer than what is shown says how far it looked", () => {
  assert.match(src("components/Workspace/FileViewer.tsx"), /shown < doc\.numPages \? `No matches in the first \$\{shown\} pages` : "No matches"/);
});

test("a code token named like a layout class (TOML's table) stays in its line", () => {
  assert.match(src("components/Renderers/codeTokens.css"), /\.mz-hl \.token \{ display: inline;/);
});
