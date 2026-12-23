// A prompt a goal sends its lead is a line in the chat, not words you never typed.
import test from "node:test";
import assert from "node:assert/strict";
import { goalTurnNotice } from "../src/lib/systemTurn.ts";

const sent = (note) => [{ type: "hidden_text", text: note }, { type: "text", text: "Read the board." }];

test("a goal's own prompts are named; an automation's keeps your words", () => {
  assert.equal(goalTurnNotice(sent('This message was sent by the check-in clock of the goal "Tides", not typed by the user')), "Goal check-in");
  assert.equal(goalTurnNotice(sent('This message was sent by the goal "Tides", not typed by the user. The goal is done when: x')), "The lead plans the goal");
  assert.equal(goalTurnNotice(sent('This message was sent by the goal "Tides", not typed by the user.\nThe finish line: x\n\nThe results:\n')), "The lead checks the results");
  assert.equal(goalTurnNotice(sent('This message was sent by the trigger "Notice" (schedule)')), null);
  assert.equal(goalTurnNotice([{ type: "text", text: "This message was sent by the goal " }]), null);
});
