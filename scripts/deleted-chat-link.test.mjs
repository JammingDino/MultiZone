// A link to a chat deleted since (a goal's lead, a run's step) says so. It opened a blank tab that never filled (T206).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";

const src = readFileSync(new URL("../src/store/app.ts", import.meta.url), "utf8");
const from = src.indexOf("async setActiveChat(id"), body = src.slice(from, src.indexOf("\n  },", from));

test("a chat that is not in the list is looked for once more, and no tab opens for one that is gone", () => {
  const looked = body.indexOf("get().refreshChats()"), said = body.indexOf('reportError("Couldn\'t open it")'), opens = body.indexOf("updateTabLayout");
  assert.ok(looked > 0 && looked < said && said < opens, body.slice(0, 700));
});

test("a chat looked for in vain or late doesn't take the front from one opened meanwhile (T253)", async () => {
  let there = () => {}, state = { appSettings: {}, chatsLoaded: true, chats: [], activeChatId: null };
  state.refreshChats = () => new Promise((r) => { there = () => { state.chats = [{ id: "slow" }]; r(); }; });
  const head = stripTypeScriptTypes(`({ async setActiveChat(id, where) {${body.slice(body.indexOf("{", body.indexOf(") {")) + 1, body.indexOf("const timed"))} opened.push(id); } })`);
  const opened = [], { setActiveChat } = new Function("get", "opened", "reportError", `return ${head}`)(() => state, opened, () => () => {});
  const slow = setActiveChat("slow");
  state.activeChatId = "next"; // the user went on
  there(); await slow;
  assert.deepEqual(opened, []);
  state.chats = [];
  const again = setActiveChat("slow"); there(); await again;
  assert.deepEqual(opened, ["slow"]);
});

test("deleting a zone reads its chats again, or their message box stays off for a zone that is gone (T337)", async () => {
  const at = src.indexOf("async refreshZones() {"), code = src.slice(at, src.indexOf("// One-time cleanup", at));
  const { refreshZones } = new Function("api", "set", "get", `return ${stripTypeScriptTypes(`({ ${code} } })`)}`)(
    { listZones: async () => [{ id: "z1", chatId: null }] }, () => {}, () => state);
  let read = 0, state = { chats: [{ id: "a", zoneId: "z1" }, { id: "b", zoneId: null }], refreshChats: async () => { read++; } };
  await refreshZones();
  assert.equal(read, 0, "nothing to put right");
  state.chats.push({ id: "c", zoneId: "gone" });
  await refreshZones();
  assert.equal(read, 1);
});

test("a chat whose first answer fails takes its name from what was asked, not \"New Chat\" for good (T337)", () => {
  const at = src.indexOf("if (event.type === (get().appSettings.autoTitle"), code = src.slice(at, src.indexOf("catchUp(chatId", at));
  const named = (type, autoTitle, opening = true) => {
    const out = [], content = JSON.stringify([{ type: "text", text: "Prune the plums?" }]);
    new Function("event", "get", "isOpeningTurn", "api", "chatId", "refreshChatsSoon", stripTypeScriptTypes(code))(
      { type }, () => ({ appSettings: { autoTitle }, messagesByChat: { c: [{ role: "user", content }] } }), () => opening,
      { renameChat: async (id, title, ifUntitled) => { out.push([id, title, ifUntitled]); } }, "c", () => {});
    return out;
  };
  assert.deepEqual(named("error", true), [["c", "Prune the plums?", true]], "only over New Chat");
  assert.deepEqual(named("user_message_saved", true), [], "an answer on its way brings a generated name");
  assert.deepEqual(named("user_message_saved", false).length, 1);
  assert.deepEqual(named("error", true, false), [], "later turns leave it alone");
});
