// groupThread regroups only the chat's last round per token; it must always say what groupMessages says.
import test from "node:test";
import assert from "node:assert/strict";
import { groupMessages, groupThread, sameBotTurn } from "../src/lib/grouping.ts";
import { collectCarriedCitations } from "../src/lib/citations.ts";
import { byId, indexOfId, reuseRows } from "../src/lib/byId.ts";
import { rng } from "./seed-content.mjs";

const text = (t) => JSON.stringify([{ type: "text", text: t }]);
function chat(seed) {
  const r = rng(seed), out = [];
  let at = 1;
  const add = (role, extra = {}) => out.push({ id: `m${out.length}`, chatId: "c", role, content: text(`t${at}`), toolCalls: null, toolCallId: null, reasoning: null, zoneId: null, activeZoneId: "z", consultId: null, createdAt: (at += r() < 0.1 ? 0 : 1), ...extra });
  for (let i = 0; i < 1 + r() * 6; i++) {
    if (r() < 0.9) add("user");
    for (let k = 0; k < r() * 4; k++) {
      const z = r() < 0.4 ? { zoneId: r() < 0.5 ? "za" : "zb" } : {};
      if (r() < 0.4) { const id = `t${at}`; add("assistant", { ...z, toolCalls: JSON.stringify([{ id, type: "function", function: { name: "smart_search", arguments: "{}" } }]) }); add("tool", { ...z, toolCallId: id, content: text(JSON.stringify({ results: [{ ref: 1, url: `https://e.x/${at}`, title: "T" }] })) }); }
      else add(r() < 0.1 ? "system" : "assistant", z);
    }
  }
  return out;
}
const live = (id) => ({ messageId: id, content: "hello", reasoning: "", pendingTools: [], phase: "answering" });

test("the same turns as grouping the whole chat, streaming or not", () => {
  for (let seed = 1; seed <= 400; seed++) {
    const msgs = chat(seed);
    for (const [s, p] of [[undefined, {}], [live("s"), {}], [undefined, { za: live("p") }], [live("s"), { zb: live("p") }]])
      for (const order of [[], ["zb", "za"]])
        assert.deepEqual(groupThread(msgs, s, p, order), groupMessages(msgs, s, p, order), `seed ${seed}`);
  }
});

test("settled turns are the same objects from one token to the next, and an edited answer is not", () => {
  const order = [], msgs = chat(7);
  const a = groupThread(msgs, live("s"), {}, order), b = groupThread(msgs, live("s"), {}, order);
  assert.ok(a.length > 3);
  assert.ok(a.slice(0, -2).every((u, i) => u === b[i]));
  const at = msgs.findIndex((m) => m.role === "assistant" && !m.zoneId && !m.toolCalls);
  const edited = msgs.map((m, i) => (i === at ? { ...m, content: text("new words") } : m));
  const turn = (list) => groupMessages(list, undefined).find((u) => u.type === "bot" && u.messageIds.includes(msgs[at].id));
  assert.equal(sameBotTurn(turn(msgs), turn(edited)), false);
});

test("carried sources: the last search before the turn, as a walk from the start finds it", () => {
  for (let seed = 1; seed <= 100; seed++) {
    const msgs = chat(seed);
    for (const [i, m] of msgs.entries()) {
      const last = msgs.slice(0, i).findLast((x) => x.role === "tool");
      assert.deepEqual(collectCarriedCitations(msgs, m.id).map((c) => c.url), last ? [JSON.parse(JSON.parse(last.content)[0].text).results[0].url] : []);
    }
  }
});

test("a question after research can cite every page it read, not only the last few (T337)", () => {
  const said = (id, role, extra) => ({ id, chatId: "c", role, content: text(id), toolCalls: null, toolCallId: null, createdAt: 1, ...extra });
  const fetched = (id, rows) => [said(`a${id}`, "assistant", { toolCalls: JSON.stringify([{ id, type: "function", function: { name: "smart_fetch", arguments: "{}" } }]) }),
    said(`t${id}`, "tool", { toolCallId: id, content: text(JSON.stringify({ results: rows.map(([ref, page]) => ({ ref, url: `https://e.x/${page}`, title: page })) })) })];
  const refs = (msgs) => collectCarriedCitations(msgs, "q2").map((c) => [c.refs, c.title]);
  assert.deepEqual(refs([said("q1", "user"), ...fetched("1", [[1, "plum"], [2, "compost"]]), ...fetched("2", [[3, "water"], [4, "plum"]]), said("q2", "user")]),
    [[[1, 4], "plum"], [[2], "compost"], [[3], "water"]]);
  // Two searches that each start from 1 (an old chat), or an earlier question's: the last one's numbers.
  assert.deepEqual(refs([said("q1", "user"), ...fetched("1", [[1, "plum"]]), ...fetched("2", [[1, "water"]]), said("q2", "user")]), [[[1], "water"]]);
  assert.deepEqual(refs([said("q0", "user"), ...fetched("1", [[1, "plum"]]), said("q1", "user"), ...fetched("2", [[2, "water"]]), said("q2", "user")]), [[[2], "water"]]);
});

test("byId and indexOfId", () => {
  const l = [{ id: "a" }, { id: "b" }];
  assert.equal(byId(l, "b"), l[1]); assert.equal(indexOfId(l, "b"), 1);
  assert.equal(byId(l, "x"), undefined); assert.equal(indexOfId(l, null), -1); assert.equal(byId(undefined, "a"), undefined);
});

test("a re-read that finds nothing new is the old list, and one changed row keeps the rest", () => {
  const prev = [{ id: "a", title: "A" }, { id: "b", title: "B" }, { id: "c", title: "C" }];
  const copy = () => prev.map((r) => ({ ...r }));
  assert.equal(reuseRows(prev, copy()), prev);
  const edited = reuseRows(prev, copy().map((r) => (r.id === "b" ? { ...r, title: "B2" } : r)));
  assert.deepEqual(edited.map((r) => r.title), ["A", "B2", "C"]);
  assert.equal(edited[0], prev[0]);
  assert.equal(edited[2], prev[2]);
  const moved = reuseRows(prev, copy().reverse());
  assert.notEqual(moved, prev);
  assert.equal(moved[0], prev[2]);
  assert.equal(reuseRows(prev, copy().slice(0, 2)).length, 2);
  assert.notEqual(reuseRows(prev, copy().map(({ title, ...r }) => r))[0], prev[0]); // a field that went away
});

test("a picture in an answer (brought over from ChatGPT) is a block before its words, and not in what is copied", () => {
  const url = "data:image/png;base64,AA==";
  const answer = { id: "a", chatId: "c", role: "assistant", content: JSON.stringify([{ type: "image_url", image_url: { url } }, { type: "text", text: "A fox." }]), toolCalls: null, toolCallId: null, reasoning: null, zoneId: null, activeZoneId: "z", consultId: null, createdAt: 1 };
  const [turn] = groupMessages([answer], undefined, {}, []);
  assert.deepEqual(turn.blocks, [{ kind: "pictures", urls: [url] }, { kind: "text", text: "A fox." }]);
  assert.ok(sameBotTurn(turn, groupMessages([{ ...answer }], undefined, {}, [])[0]));
});
