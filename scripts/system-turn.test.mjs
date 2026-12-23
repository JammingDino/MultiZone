// A prompt a goal sends its lead is a line in the chat, not words you never typed.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { goalRetryError, goalTurnNotice } from "../src/lib/systemTurn.ts";

const sent = (note) => [{ type: "hidden_text", text: note }, { type: "text", text: "Read the board." }];

test("a goal's own prompts are named; an automation's keeps your words", () => {
  assert.equal(goalTurnNotice(sent('This message was sent by the check-in clock of the goal "Tides", not typed by the user')), "Goal check-in");
  assert.equal(goalTurnNotice(sent('This message was sent by the goal "Tides", not typed by the user. The goal is done when: x')), "The lead plans the goal");
  assert.equal(goalTurnNotice(sent('This message was sent by the goal "Tides", not typed by the user.\nThe finish line: x\n\nThe results:\n')), "The lead checks the results");
  assert.equal(goalTurnNotice(sent('This message was sent by the trigger "Notice" (schedule)')), null);
  assert.equal(goalTurnNotice([{ type: "text", text: "This message was sent by the goal " }]), null);
});

test("a goal's retry to a worker is read back out of the words goals.rs sends", () => {
  const rs = readFileSync(new URL("../src-tauri/src/goals.rs", import.meta.url), "utf8");
  const sends = [...rs.matchAll(/format!\("(Your turn failed \(\{e\}\)[^"]*)"\)/g)].map((m) => m[1]);
  assert.equal(sends.length, 2);
  for (const s of sends) assert.equal(goalRetryError([{ type: "text", text: s.replace("{e}", 'Provider error: 500 (busy)\n{"a":1}') }]), 'Provider error: 500 (busy)\n{"a":1}');
  assert.equal(goalRetryError([{ type: "text", text: "Your turn failed (no idea), try again" }]), null);
});
