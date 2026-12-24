// When a turn's end is announced, and as what (0.18.1).
//
// The failure to guard against is noise: a question announced twice (once as a
// question, once as "finished"), or an error followed by a "finished" for the
// same turn. A toast that repeats itself is a toast people learn to dismiss.

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { chatNoteId, competeNotice, finishedNotice, sendTestNotification } from "../src/lib/notify.ts";

const answer = (text) => ({
  role: "assistant",
  zoneId: null,
  content: JSON.stringify([{ type: "text", text }]),
});

test("a plain turn ends with the first line of its answer", () => {
  finishedNotice("a", { type: "user_message_saved" }, []);
  const n = finishedNotice("a", { type: "done" }, [answer("## All tests pass\n\nDetails…")]);
  assert.deepEqual(n, { title: "Finished", body: "All tests pass" });
});

test("a question is not announced again as finished", () => {
  finishedNotice("b", { type: "user_message_saved" }, []);
  finishedNotice("b", { type: "tool_call_result", name: "ask_user", index: 0, result: '{"status":"waiting_for_user"}' }, []);
  assert.equal(finishedNotice("b", { type: "done" }, [answer("Which one?")]), null);
});

test("an error is announced once, and its done stays quiet", () => {
  finishedNotice("c", { type: "user_message_saved" }, []);
  assert.equal(finishedNotice("c", { type: "error", message: "boom" }, []).title, "Couldn't finish the answer");
  assert.equal(finishedNotice("c", { type: "done" }, []), null);
});

test("a guard stop is named at the done that follows it", () => {
  finishedNotice("d", { type: "user_message_saved" }, []);
  finishedNotice("d", { type: "runaway", kind: "repeat", label: "Repeating the same call" }, []);
  assert.deepEqual(finishedNotice("d", { type: "done" }, []), { title: "Stopped", body: "Repeating the same call" });
});

test("the next turn starts clean", () => {
  finishedNotice("e", { type: "error", message: "x" }, []);
  finishedNotice("e", { type: "user_message_saved" }, []);
  assert.equal(finishedNotice("e", { type: "done" }, [answer("ok")]).title, "Finished");
});

test("a research run's end names its question", () => {
  finishedNotice("f", { type: "user_message_saved" }, []);
  finishedNotice("f", { type: "research", run: { status: "running", question: "Why is the sky blue?" } }, []);
  finishedNotice("f", { type: "research", run: { status: "done", question: "Why is the sky blue?" } }, []);
  assert.deepEqual(finishedNotice("f", { type: "done" }, [answer("Rayleigh")]), { title: "Research finished", body: "Why is the sky blue?" });
});

test("a research run that answered early says so as the card does, not stopped", () => {
  const run = { status: "done", question: "Why?", stopReason: "stuck", searches: 2, maxSearches: 8, fetches: 1, maxFetches: 6 };
  finishedNotice("g", { type: "research", run }, []);
  const { body } = finishedNotice("g", { type: "done" }, [answer("x")]);
  assert.equal(body, "Why? · answered without using the rest of its budget (searches 2/8 · pages 1/6)");
});

test("in a browser that hasn't been asked yet, the test asks and sends (sweep 32)", async () => {
  // No shell: the plugin's call for "not asked yet" fails, as a browser's does.
  const sent = [];
  let asked = 0;
  class N {
    static permission = "default";
    static async requestPermission() { asked++; N.permission = "granted"; return "granted"; }
    constructor(title, o) { sent.push([title, o?.body]); }
  }
  globalThis.window = { Notification: N };
  try {
    assert.equal(await sendTestNotification(), true);
    assert.equal(asked, 1);
    assert.deepEqual(sent, [["MultiZone", "Notifications are on."]]);
  } finally {
    delete globalThis.window;
  }
});

test("a compete run is announced once per status: ranked needs you, failed is finished", () => {
  const run = (status) => ({ id: "r1", status, task: "fix the parser" });
  assert.equal(competeNotice(run("running")), null);
  assert.deepEqual(competeNotice(run("ranked")), { kind: "waiting", title: "Compete: pick a winner", body: "fix the parser" });
  assert.equal(competeNotice(run("ranked")), null);
  assert.equal(competeNotice({ id: "r2", status: "failed", task: "t" }).kind, "finished");
});

test("a chat's notice id is stable, positive and matches phone_notify.rs", () => {
  assert.equal(chatNoteId("abc"), chatNoteId("abc"));
  assert.notEqual(chatNoteId("abc"), chatNoteId("abd"));
  assert.equal(chatNoteId("a"), 0x640c292c);
});

test("a notice about a locked chat shows nothing from inside it, on the computer and on the phone", () => {
  const src = (f) => readFileSync(new URL(`../${f}`, import.meta.url), "utf8");
  assert.match(src("src/store/app.ts"), /notifyWaiting\(title, preview && !lockRoot\(s\.chats, chatId\) \? body : "", flash, chatId\)/);
  assert.match(src("src-tauri/src/phone_notify.rs"), /let preview = preview && crate::chat_lock::lock_root\(db, chat_id\)/);
});
