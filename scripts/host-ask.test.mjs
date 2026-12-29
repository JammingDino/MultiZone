// Asking the host's agent from a joined board (live sharing phase 4): the panel's state from the host's stream.
// The pitfall (guest-chat-busy.test.mjs): a page left busy for good when a turn's end was never seen.
import test from "node:test";
import assert from "node:assert/strict";
import { emptyAsk, fromChat, onStream, refused, reread, sent } from "../src/lib/hostAsk.ts";

const run = (s, evs) => evs.reduce(onStream, s);
const answer = [
  { type: "user_message_saved", message: { id: "u1", role: "user", author: "Ben", content: "What is the plan?" } },
  { type: "assistant_start", messageId: "a1" },
  { type: "token", delta: "Draw " }, { type: "token", delta: "boxes." },
];

test("the answer shows as it streams, and the saved message replaces it", () => {
  let s = run(sent(emptyAsk), answer);
  assert.equal(s.busy, true);
  assert.deepEqual(s.msgs.map((m) => [m.who, m.text]), [["Ben", "What is the plan?"], ["Host's agent", "Draw boxes."]]);
  s = run(s, [{ type: "assistant_saved", message: { id: "a1", role: "assistant", content: JSON.stringify([{ type: "text", text: "Draw boxes." }]) } }, { type: "done" }]);
  assert.equal(s.msgs.length, 2);
  assert.equal(s.msgs[1].text, "Draw boxes.");
});

test("an answer the host makes again takes the old one away as its turn begins", () => {
  let s = run(emptyAsk, [answer[0], { type: "assistant_saved", message: { id: "a1", role: "assistant", content: "Old." } }, { type: "done" }]);
  s = run(s, [{ type: "answer_removed", ids: ["a1"] }, { type: "assistant_start", messageId: "a2" }, { type: "token", delta: "New." }]);
  assert.deepEqual(s.msgs.map((m) => m.text), ["What is the plan?", "New."]);
});

test("done, cancelled and error each clear busy, so the next question can go", () => {
  for (const end of [{ type: "done" }, { type: "cancelled" }, { type: "error", message: "model offline" }]) {
    const s = run(sent(emptyAsk), [...answer, end]);
    assert.equal(s.busy, false, end.type);
  }
  assert.match(run(sent(emptyAsk), [{ type: "error", message: "model offline" }]).notice, /Model offline\.$/);
  const raw = 'provider error: chat/completions 400 Bad Request: {"error":{"message":"org-123 at https://gateway.example"}}';
  assert.equal(run(sent(emptyAsk), [{ type: "error", message: raw }]).notice, "The host's agent couldn't answer. The host can see why.");
});

test("a missed done: the host's own word on a re-read frees the panel", () => {
  const s = run(sent(emptyAsk), answer); // the stream dropped here; the answer finished on the host
  assert.equal(s.busy, true);
  const again = fromChat({ busy: false, messages: [{ id: "u1", role: "user", author: "Ben", content: "Q" }, { id: "a1", role: "assistant", content: "Done." }] });
  assert.equal(again.busy, false);
  assert.deepEqual(again.msgs.map((m) => m.text), ["Q", "Done."]);
});

test("a refusal shows the host's words and leaves the panel free to try again", () => {
  for (const why of ["You've used today's limit of $1.00 on the host's agent.", "The host made you view-only.", "the agent is still answering; send yours when it's done"]) {
    const s = refused(sent(emptyAsk), why);
    assert.equal(s.busy, false);
    assert.equal(s.notice, why);
  }
  assert.equal(sent(refused(emptyAsk, "x")).notice, "", "a new question clears the old refusal");
});

test("an empty reply of tools only is not shown, and view-only is read from the host", () => {
  const s = run(emptyAsk, [{ type: "assistant_start", messageId: "a2" }, { type: "assistant_saved", message: { id: "a2", role: "assistant", content: "" } }]);
  assert.equal(s.msgs.length, 0);
  assert.equal(fromChat({ canEdit: false, messages: [] }).canEdit, false);
});

test("a page asleep from one answer into the next has what it missed, and the new answer's words go to no other", () => {
  const asleep = run(sent(emptyAsk), answer); // "Draw boxes." half written
  const now = { busy: true, messages: [
    { id: "u1", role: "user", author: "Ben", content: "What is the plan?" }, { id: "a1", role: "assistant", content: "Draw boxes. Then arrows." }, { id: "u2", role: "user", author: "Ana", content: "And after?" }] };
  let s = reread(asleep, now, now.messages);
  assert.deepEqual(s.msgs.map((m) => m.text), ["What is the plan?", "Draw boxes. Then arrows.", "And after?"]);
  // Joined in the middle of an answer of two steps: the first is saved, the second's start was not seen.
  s = reread(emptyAsk, now, now.messages.slice(0, 2));
  s = run(s, [{ type: "token", delta: "Colour them." }, { type: "tool_call_start", name: "read" }]);
  assert.equal(s.msgs.at(-1).text, "Draw boxes. Then arrows.");
  s = run(s, [{ type: "assistant_saved", message: { id: "a2", role: "assistant", content: "Colour them." } }, { type: "done" }]);
  assert.deepEqual(s.msgs.map((m) => m.text), ["What is the plan?", "Draw boxes. Then arrows.", "Colour them."]);
  // The stream ahead of a read keeps what the read hasn't.
  assert.deepEqual(reread(asleep, now, now.messages.slice(0, 1)).msgs.map((m) => m.text), ["What is the plan?", "Draw boxes."]);
});

test("a think tag the answer talks about is part of it", () => {
  const s = fromChat({ messages: [{ id: "a", role: "assistant", content: "<think>hm</think>Use the `<think>` tag, then close it." }] });
  assert.equal(s.msgs[0].text, "Use the `<think>` tag, then close it.");
});

test("an answer too long to be sent on is whole again after its end and a read of the chat", () => {
  // src-tauri/src/remote/joined.rs (`too_long`): the end comes without its words, the rest as "read it again".
  const s = onStream(run(sent(emptyAsk), answer), { type: "error" });
  assert.equal(s.busy, false);
  assert.match(s.notice, /couldn't answer\. .+[.!?]$/);
  const whole = reread(s, { busy: false }, [{ id: "u1", role: "user", author: "Ben", content: "What is the plan?" }, { id: "a1", role: "assistant", content: "Draw boxes. And arrows." }]);
  assert.deepEqual(whole.msgs.map((m) => m.text), ["What is the plan?", "Draw boxes. And arrows."]);
});
