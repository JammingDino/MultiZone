// What the window makes of a turn's events (T301): a chat gathered from events, one opened mid-turn, side answers, and queued chips.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { build } from "esbuild";

const src = new URL("../src", import.meta.url).pathname;
const { outputFiles } = await build({
  stdin: { contents: `export { useApp } from "@/store/app";`, resolveDir: src, loader: "ts" },
  bundle: true, write: false, format: "esm", alias: { "@": src }, define: { "import.meta.env": "{}" }, loader: { ".css": "empty" }, logLevel: "silent",
});
const answers = {};
globalThis.localStorage = { getItem: () => null, setItem() {}, removeItem() {}, key: () => null, length: 0 };
globalThis.window = globalThis;
globalThis.location = new URL("tauri://localhost/");
globalThis.document = { visibilityState: "visible", hasFocus: () => true, addEventListener() {}, documentElement: { toggleAttribute() {}, setAttribute() {}, style: {} } };
globalThis.addEventListener ??= () => {}; globalThis.removeEventListener ??= () => {};
globalThis.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
const later = globalThis.setTimeout;
globalThis.requestAnimationFrame = () => 0; // nothing is painted here
globalThis.cancelAnimationFrame = () => {};
globalThis.setTimeout = (f, ms, ...a) => { const t = later(f, ms, ...a); if (ms > 1000) t.unref(); return t; }; // the store's half-minute tidy-up doesn't hold the run open
globalThis.__TAURI_INTERNALS__ = { invoke: async (c, a) => (answers[c] ? answers[c](a) : []), transformCallback: () => 0 };
const { useApp } = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].text).toString("base64"));

useApp.setState({ loadThemeFromBackend: async () => {}, loadAppSettings: async () => {} }); // they draw on the page, and there is none

const app = useApp.getState;
const msg = (id, role = "assistant", more = {}) => ({ id, chatId: "c", role, content: "[]", createdAt: 1, zoneId: null, toolCalls: null, ...more });
const ids = (c) => (app().messagesByChat[c] ?? []).map((m) => m.id);
const state = (more) => ({ running: true, answering: true, interrupted: null, failed: null, runaway: [], limitResume: null, ...more });
const chats = [];
answers.list_chats = async () => chats;
let n = 0;
/** A fresh chat, whose stored messages are `stored`. */
function chat(stored, turn = state()) {
  const id = `c${n++}`;
  answers.get_messages = async () => stored;
  answers.chat_turn_state = async () => turn;
  chats.push({ id, title: "t" });
  useApp.setState({ chats: [...chats], chatsLoaded: true });
  return id;
}
const soon = () => new Promise((r) => setTimeout(r, 20));

test("a chat gathered from events is read whole when it is opened, though its answer is still coming", async () => {
  const c = chat([msg("old", "user"), msg("older-answer"), msg("new", "user")]);
  app().applyStreamEvent(c, { type: "user_message_saved", message: msg("new", "user") });
  app().applyStreamEvent(c, { type: "assistant_start", messageId: "a" });
  await app().setActiveChat(c);
  assert.deepEqual(ids(c), ["old", "older-answer", "new"]);
});

test("a message saved while the chat is read is neither lost nor shown twice", async () => {
  const c = chat([]);
  let give;
  answers.get_messages = () => new Promise((r) => (give = r));
  const reading = app().loadMessages(c);
  await soon();
  app().applyStreamEvent(c, { type: "user_message_saved", message: msg("q", "user") });
  app().applyStreamEvent(c, { type: "assistant_saved", message: msg("late") });
  give([msg("q", "user")]);
  await reading;
  assert.deepEqual(ids(c), ["q", "late"]);
  app().applyStreamEvent(c, { type: "assistant_saved", message: msg("late") });
  assert.deepEqual(ids(c), ["q", "late"]);
});

test("a chat opened while only a side answer is written doesn't wait for its own", async () => {
  const c = chat([msg("q", "user"), msg("a")], state({ answering: false }));
  await app().loadMessages(c);
  await soon();
  assert.equal(app().streamingByChat[c], undefined);
  // The side answer shows from its next word, not from its next step.
  app().applyStreamEvent(c, { type: "token", delta: "hi" }, "z");
  assert.equal(app().perspectiveStreamsByChat[c].z.content, "hi");
  const d = chat([msg("q", "user")]);
  await app().loadMessages(d);
  await soon();
  assert.equal(app().streamingByChat[d].phase, "joined");
});

test("back after a gap, a side answer that ended in it is no longer at work", async () => {
  const c = chat([msg("q", "user"), msg("a"), msg("za", "assistant", { zoneId: "z" })], state({ answering: false }));
  app().applyStreamEvent(c, { type: "assistant_start", messageId: "a" });
  app().applyStreamEvent(c, { type: "assistant_start", messageId: "za" }, "z");
  app().applyStreamEvent(c, { type: "assistant_start", messageId: "yb" }, "y");
  await app().resyncAfterReconnect();
  assert.equal(app().streamingByChat[c], undefined);
  assert.deepEqual(Object.keys(app().perspectiveStreamsByChat[c]), ["y"]);
  assert.deepEqual(ids(c), ["q", "a", "za"]);
});

test("back after a gap, a step saved in it isn't shown as being written too", async () => {
  const c = chat([msg("q", "user"), msg("step", "assistant", { toolCalls: '[{"id":"t"}]' })]);
  app().applyStreamEvent(c, { type: "assistant_start", messageId: "step" });
  app().applyStreamEvent(c, { type: "token", delta: "half" });
  await app().resyncAfterReconnect();
  assert.equal(app().streamingByChat[c].content, "");
});

test("a read done beside a slower one says so in its lane, until its step is over", () => {
  const c = chat([]);
  for (const lane of [undefined, "z"]) {
    const live = () => (lane ? app().perspectiveStreamsByChat[c][lane] : app().streamingByChat[c]);
    app().applyStreamEvent(c, { type: "assistant_start", messageId: `a${lane}` }, lane);
    app().applyStreamEvent(c, { type: "tool_call_ready", id: "call_1" }, lane);
    app().applyStreamEvent(c, { type: "tool_call_ready", id: "call_2" }, lane);
    assert.deepEqual(live().readyCalls, ["call_1", "call_2"]);
    app().applyStreamEvent(c, { type: "assistant_start", messageId: `b${lane}` }, lane);
    assert.equal(live().readyCalls, undefined, "the next step's calls may have the same names");
  }
});

test("one lane's end leaves another lane's question", () => {
  const c = chat([]);
  app().applyStreamEvent(c, { type: "assistant_start", messageId: "a" });
  app().applyStreamEvent(c, { type: "question_asked", id: "own", questions: [] });
  app().applyStreamEvent(c, { type: "question_asked", id: "beside", questions: [] }, "z");
  app().applyStreamEvent(c, { type: "done" });
  assert.deepEqual(app().questionsByChat[c].map((q) => q.id), ["beside"]);
  app().applyStreamEvent(c, { type: "tool_call_result", index: 0, name: "ask_user", result: "{}" }, "z");
  assert.equal(app().questionsByChat[c], undefined);
});

test("back after a gap, a question answered in it goes and one asked in it shows", async () => {
  const c = chat([], state({ answering: false })), d = chat([]);
  const q = (id, chatId) => ({ id, chatId, questions: [], requestedAt: 1 });
  app().applyStreamEvent(c, { type: "question_asked", id: "gone", questions: [] }, "z");
  answers.pending_questions = async () => { app().applyStreamEvent(c, { type: "question_asked", id: "meanwhile", questions: [] }, "z"); return [q("new", d)]; };
  await app().resyncAfterReconnect();
  await soon();
  assert.deepEqual([c, d].map((x) => app().questionsByChat[x].map((q) => q.id)), [["meanwhile"], ["new"]]);
  answers.pending_questions = async () => { throw new Error("cut off"); };
  await app().resyncAfterReconnect();
  await soon();
  assert.equal(app().questionsByChat[d].length, 1, "a read that failed says nothing");
});

test("a queued message's chip goes when the turn takes it, however late the call answers", async () => {
  const c = chat([]);
  answers.queue_chat_message = async ({ id }) => { app().applyStreamEvent(c, { type: "pending_cleared", ids: [id] }); return { running: true, id }; };
  assert.equal(await app().queuePendingMessage(c, "hi", "steer"), true);
  assert.equal(app().pendingByChat[c], undefined);
  answers.queue_chat_message = async ({ id }) => { app().applyStreamEvent(c, { type: "pending_queued", id, text: "hi" }); return { running: true, id }; };
  await app().queuePendingMessage(c, "hi", "steer");
  assert.deepEqual(app().pendingByChat[c].map((p) => p.mode), ["steer"], "one chip, and still for the next step");
  answers.queue_chat_message = async () => ({ running: false, id: null });
  await app().queuePendingMessage(c, "hi", "next");
  assert.equal(app().pendingByChat[c].length, 1);
});

test("an approval that didn't get through is said, one answered elsewhere first isn't", async () => {
  const c = chat([]);
  answers.respond_tool_approval = async () => { throw new Error("not found: nothing is waiting"); };
  await app().respondApproval(c, null, true);
  answers.respond_tool_approval = async () => { throw new Error("Failed to fetch"); };
  answers.pending_approvals = async () => [];
  await app().respondApproval(c, null, true); // only its reply was lost
  answers.pending_approvals = async () => [{ chatId: c, zoneId: null, requestedAt: 1 }];
  await assert.rejects(app().respondApproval(c, null, true), /Failed to fetch/);
  // The chat's own card says it, as the bar and a board do.
  const card = readFileSync(new URL("../src/components/Chat/ChatPanel.tsx", import.meta.url), "utf8");
  assert.equal(card.match(/respondApproval\(chatId, pa\.zoneId, .*\)\.catch\(unanswered\)/g)?.length, 2);
});

test("back after a gap, a helper's wait for the plan limit that ended in it goes and one begun in it shows", async () => {
  const wait = (chatId) => ({ chatId, zoneId: null, resetsAt: 1, attempts: 0, createdAt: 0 });
  useApp.setState({ limitResumeByChat: { ended: wait("ended") } });
  answers.list_limit_resumes = async () => [wait("begun")];
  await app().resyncAfterReconnect();
  await soon();
  assert.deepEqual(Object.keys(app().limitResumeByChat), ["begun"]);
  answers.list_limit_resumes = async () => { throw new Error("cut off"); };
  await app().resyncAfterReconnect();
  await soon();
  assert.deepEqual(Object.keys(app().limitResumeByChat), ["begun"], "a read that failed says nothing");
  delete answers.list_limit_resumes;
  useApp.setState({ limitResumeByChat: {} });
});

test("naming a study tab leaves the goal tabs their names, in memory only", () => {
  const kept = [], was = globalThis.localStorage.setItem;
  globalThis.localStorage.setItem = (_k, v) => kept.push(v);
  useApp.setState({ studyTabTitles: { "goal:g": "Ship it" } });
  app().setStudyTabTitle("study:set:s", "Quiz");
  globalThis.localStorage.setItem = was;
  assert.deepEqual(app().studyTabTitles, { "goal:g": "Ship it", "study:set:s": "Quiz" });
  assert.ok(!kept.join().includes("Ship it"));
});

test("a reconnect reads the list of interrupted runs, and a list that comes late brings back none resumed or dismissed (T379)", async () => {
  const run = (chatId) => ({ chatId, turnId: `turn ${chatId}`, at: 1 });
  let arrive;
  answers.list_interrupted_runs = () => new Promise((r) => { arrive = () => r([run("a"), run("b"), run("d"), run("e")]); });
  useApp.setState({ interruptedByChat: {}, streamingByChat: {}, activeChatId: null });
  await app().resyncAfterReconnect(); // the first read failed while out of reach: this is the one that brings it
  arrive(); await new Promise((r) => later(r, 0));
  assert.deepEqual(Object.keys(app().interruptedByChat), ["a", "b", "d", "e"]);

  useApp.setState({ interruptedByChat: { a: run("a"), d: run("d") } });
  const late = app().loadInterruptedRuns();
  app().dismissInterrupted("a");
  app().resumeRun("d"); // the call is still out
  useApp.setState({ streamingByChat: { e: {} } }); // resumed in another window: heard by its events
  useApp.setState((s) => ({ interruptedByChat: { ...s.interruptedByChat, c: run("c") } })); // heard of since asking
  arrive(); await late;
  assert.deepEqual(Object.keys(app().interruptedByChat).sort(), ["b", "c"]);
});

test("reads side by side are one stretch of tool time, and what still runs is named", () => {
  const c = chat([]), now = Date.now;
  let at = now();
  Date.now = () => at;
  const on = (type, name) => app().applyStreamEvent(c, type === "start" ? { type: "assistant_start", messageId: name } : { type: `tool_call_${type}`, index: 0, name, result: "{}" });
  try {
    app().applyStreamEvent(c, { type: "user_message_saved", message: msg("q", "user") });
    on("start", "a");
    app().applyStreamEvent(c, { type: "token", delta: "x", at: 0 });
    on("executing", "smart_fetch"); on("executing", "smart_search");
    at += 1000; on("result", "smart_fetch");
    assert.equal(app().streamingByChat[c].runningTool, "smart_search");
    at += 500; on("result", "smart_search");
    assert.equal(app().streamingByChat[c].runningTool, null);
    assert.equal(app().turnByChat[c].toolMs, 1500);
    on("executing", "read"); at += 200; on("result", "read");
    assert.equal(app().turnByChat[c].toolMs, 1700);
    // The loop guard's stop leaves one without an answer of its own: the next step ends its time.
    on("executing", "read"); at += 100; on("start", "b"); at += 5000;
    assert.deepEqual([app().turnByChat[c].toolMs, app().turnByChat[c].toolStartedAt], [1800, null]);
  } finally { Date.now = now; }
});

test("a stopped answer keeps its own time and size, whatever words were still on their way (T495)", async () => {
  const c = chat([]), now = Date.now;
  let at = now();
  Date.now = () => at;
  const on = (event, zone) => app().applyStreamEvent(c, event, zone);
  const word = (delta, zone) => on({ type: "token", delta, at: 0 }, zone);
  try {
    on({ type: "user_message_saved", message: msg("q", "user") });
    for (const z of [undefined, "z"]) { on({ type: "assistant_start", messageId: "a" }, z); word("x".repeat(400), z); }
    at += 8000;
    await app().stopChat(c);
    at += 60;
    for (const z of [undefined, "z"]) {
      word("late", z);
      assert.equal(app().streamingByChat[c], undefined);
      assert.deepEqual(app().perspectiveStreamsByChat[c], {});
      on({ type: "assistant_saved", message: msg(`saved${z ?? ""}`, "assistant", { zoneId: z ?? null }) }, z);
      const { durationMs, contentChars } = app().statsByMessage[`saved${z ?? ""}`];
      assert.deepEqual([durationMs, contentChars], [8000, 400]);
      on({ type: "cancelled" }, z);
    }
    // The next answer, also one this window joins part-way, is shown.
    word("next");
    assert.equal(app().streamingByChat[c].content, "next");
    // A stop that never reached the computer: the answer goes on, and so does the screen.
    answers.cancel_stream = async () => { throw new Error("offline"); };
    await assert.rejects(app().stopChat(c));
    word("more");
    assert.equal(app().streamingByChat[c].content, "more");
  } finally { Date.now = now; delete answers.cancel_stream; }
});

test("the end of an answer moves its chat on in the list; a step of it, or an older word, doesn't (T495)", () => {
  const c = chat([]), time = () => app().chats.find((x) => x.id === c).updatedAt;
  const saved = (createdAt, more) => app().applyStreamEvent(c, { type: "assistant_saved", message: msg(`m${createdAt}`, "assistant", { createdAt, ...more }) });
  useApp.setState((s) => ({ chats: s.chats.map((x) => (x.id === c ? { ...x, updatedAt: 100 } : x)) }));
  saved(200, { toolCalls: '[{"id":"1"}]' });
  assert.equal(time(), 100);
  saved(300);
  assert.equal(time(), 300);
  saved(250);
  assert.equal(time(), 300);
});
