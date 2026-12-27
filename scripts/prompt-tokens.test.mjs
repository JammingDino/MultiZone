// Commands and folders as words in a prompt (0.20.1).

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { slashAt, segments, commandState, commandsIn, replaceRange, replaceTyped, withoutCommand, commandName, holdsCommandOrPath, sentPaths } from "../src/lib/promptTokens.ts";

const known = new Set(["review", "commit", "impeccable"]);

test("a slash opens the menu anywhere a word starts, not mid-word or in a path", () => {
  assert.deepEqual(slashAt("/rev", 4), { start: 0, end: 4, query: "rev" });
  assert.deepEqual(slashAt("fix it then /co", 15), { start: 12, end: 15, query: "co" });
  assert.deepEqual(slashAt("then /", 6), { start: 5, end: 6, query: "" });
  assert.equal(slashAt("a/b", 3), null, "mid-word");
  assert.equal(slashAt("see /usr/bin", 12), null, "a path is not a command");
  assert.equal(slashAt("plain words", 5), null);
});

test("the caret's word is replaced whole, even when the caret is inside it", () => {
  const at = slashAt("x /revi y", 6);
  assert.deepEqual(at, { start: 2, end: 7, query: "rev" });
  assert.deepEqual(replaceRange("x /revi y", at.start, at.end, "/review"), { text: "x /review y", caret: 9 });
});

test("known commands and granted paths split out of the prose", () => {
  assert.deepEqual(segments("/review the parser, then /commit", known), [
    { kind: "command", text: "/review" },
    { kind: "text", text: " the parser, then " },
    { kind: "command", text: "/commit" },
  ]);
  assert.deepEqual(segments("look in D:\\dev\\app now", known, ["D:\\dev", "D:\\dev\\app"]), [
    { kind: "text", text: "look in " },
    { kind: "path", text: "D:\\dev\\app" },
    { kind: "text", text: " now" },
  ]);
});

test("unknown names, mid-word slashes and trailing punctuation stay prose", () => {
  assert.deepEqual(segments("/nope and a/review and /review.", known), [
    { kind: "text", text: "/nope and a/review and /review." },
  ]);
});

test("an acting command comes out of the prompt with its space, and nothing else does", () => {
  assert.equal(withoutCommand("/plan", "plan"), "");
  assert.equal(withoutCommand("/Plan refactor the parser", "plan"), "refactor the parser");
  assert.equal(withoutCommand("fix this /plan please", "plan"), "fix this please");
  assert.equal(withoutCommand("do it\n/plan", "plan"), "do it");
  assert.equal(withoutCommand("see /planning and a/plan", "plan"), "see /planning and a/plan");
  assert.equal(withoutCommand("/plan why does\n    code()  fail", "plan"), "why does\n    code()  fail");
});

test("a /word is a command, the start of one, or neither", () => {
  assert.equal(commandState("/review", known), "command");
  assert.equal(commandState("/Commit", known), "command");
  assert.equal(commandState("/rev", known), "partial");
  assert.equal(commandState("/", known), "partial");
  assert.equal(commandState("/nope", known), "none");
  assert.equal(commandState("/review-pr", known), "none");
  assert.equal(commandState("/usr/bin", known), "none");
  assert.equal(commandState("review", known), "none");
});

test("only the caret's /word is drawn as becoming a command", () => {
  assert.deepEqual(segments("fix /rev", known, [], 8), [
    { kind: "text", text: "fix " },
    { kind: "partial", text: "/rev" },
  ]);
  assert.deepEqual(segments("/rev and more", known, [], 13), [{ kind: "text", text: "/rev and more" }], "caret elsewhere");
  assert.deepEqual(segments("/rev", known), [{ kind: "text", text: "/rev" }], "no caret, no partial");
  assert.deepEqual(segments("/nope", known, [], 5), [{ kind: "text", text: "/nope" }]);
  assert.deepEqual(segments("/usr/bin", known, [], 8), [{ kind: "text", text: "/usr/bin" }]);
  assert.deepEqual(segments("/review", known, [], 7), [{ kind: "command", text: "/review" }], "typed in full is a command");
});

test("commandsIn lists each invoked command once, in order, any case", () => {
  assert.deepEqual(commandsIn("/Commit then /review and /commit again", known), ["Commit", "review"]);
});

test("a skill name with spaces is one command word, the same way the backend makes it", () => {
  // The same cases as command_name's test in src-tauri/src/tools/skills.rs.
  assert.equal(commandName("Release notes"), "Release-notes");
  assert.equal(commandName("  tidy   up  "), "tidy-up");
  assert.equal(commandName("commit-conventions"), "commit-conventions");
  assert.equal(commandName("a/b (draft)"), "a-b-draft");
  assert.deepEqual(commandsIn("/release-notes for 0.21", new Set(["release-notes"])), ["release-notes"]);
  assert.equal(commandName("見積もり レビュー"), "見積もり-レビュー"); // T381
  assert.equal(commandName("مراجعة العقود!"), "مراجعة-العقود");
  assert.equal(commandName("❤\ufe0f notes"), "notes");
  assert.deepEqual(commandsIn("これを /見積もり-レビュー で", new Set(["見積もり-レビュー"])), ["見積もり-レビュー"]);
  assert.deepEqual(slashAt("/หน้า", 3), { start: 0, end: 5, query: "หน" });
});

test("spell-check goes off for a /word or a path, and stays on for prose", () => {
  for (const t of ["/review this", "then /co", "look at ~/notes", "./run.sh", "../x", "C:\\Users\\me", "edit src/lib/x.ts", "/usr/bin/env", "a\\b\\c"]) {
    assert.equal(holdsCommandOrPath(t), true, t);
  }
  for (const t of ["", "plain prose here", "and/or either", "1/2 a cup", "http: no", "end."]) {
    assert.equal(holdsCommandOrPath(t), false, t);
  }
});

test("a sent prompt's path words are drive or UNC paths, never the inside of a URL (audit 0.23.2)", () => {
  assert.deepEqual(sentPaths('read C:\\dev\\app and \\\\nas\\share\\x, not http://127.0.0.1:8804/page/a or https://x.org/b'), ["C:\\dev\\app", "\\\\nas\\share\\x,"]);
  assert.deepEqual(sentPaths("D:/repo"), ["D:/repo"]);
  // JSON pasted into a prompt: an escaped quote is not a UNC path (sweep 14).
  assert.deepEqual(sentPaths('script=[{\\\\\\"text\\\\\\":\\\\\\"hi\\\\\\"}]'), []);
});

test("a pick whose text comes later keeps what was typed meanwhile", () => {
  const pick = (now) => replaceTyped("see /no", now, 4, 7, "THE NOTES")?.text;
  assert.equal(pick("see /no"), "see THE NOTES");
  assert.equal(pick("see /no and sum it up"), "see THE NOTES and sum it up");
  assert.equal(pick("please see /notes"), "please see THE NOTES");
  assert.equal(pick("see that instead"), undefined);
});

test("a draft come back to opens no menu: nothing has placed the caret yet", () => {
  assert.equal(slashAt("/", null), null);
  const box = readFileSync(new URL("../src/components/Chat/PromptHighlight.tsx", import.meta.url), "utf8");
  assert.match(box, /const \[caret, setCaret\] = useState<number \| null>\(null\);/);
});
