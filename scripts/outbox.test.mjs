import test from "node:test";
import assert from "node:assert/strict";
import { createOutbox, createSender } from "../src/lib/outbox.ts";

const msg = (id, at = 1) => ({ at, text: id, opts: { clientId: id } });
const ids = (all) => Object.fromEntries(Object.entries(all).map(([c, held]) => [c, held.map((m) => m.text).join()]));

test("two held messages go one after another, each under its own id, and one that had arrived is not sent as part of the next", async () => {
  const sent = [];
  let down = true, all;
  const box = createOutbox(async (_, m) => { sent.push(m.text); if (down) throw new Error("answer lost"); }, (a) => { all = a; });
  box.hold("c", msg("one"));
  await assert.rejects(box.flush("c"));
  box.hold("c", msg("two"));
  down = false;
  assert.equal(await box.flush("c"), true);
  assert.deepEqual(sent, ["one", "one", "two"]);
  assert.deepEqual(all, {});
});

test("a message stays while it is sent, once, and one held meanwhile goes after it", async () => {
  const sent = [], seen = [];
  let done;
  const box = createOutbox((_, m) => { sent.push(m.text); return new Promise((ok) => { done = ok; }); }, (a) => seen.push(ids(a)), { old: [msg("before")] });
  box.hold("c", msg("one"));
  const flushing = box.flush("c");
  assert.equal(await box.flush("c"), false, "on its way already");
  box.hold("c", msg("two"));
  assert.deepEqual(seen.at(-1), { old: "before", c: "one,two" });
  done();
  await new Promise((r) => setTimeout(r));
  assert.deepEqual(seen.at(-1), { old: "before", c: "two" });
  done();
  await flushing;
  assert.deepEqual([sent, seen.at(-1)], [["one", "two"], { old: "before" }]);
});

test("a dropped chat keeps nothing", () => {
  let last;
  const box = createOutbox(async () => {}, (all, _, held, gone) => { last = [all, held, gone]; });
  box.hold("c", msg("one"));
  box.drop("c");
  assert.deepEqual(last, [{}, [], ["one"]]);
});

test("another tab's message joins this one's, and one it sent or dropped does not come back", async () => {
  let fail, all = {};
  const box = createOutbox(() => new Promise((_, no) => { fail = no; }), (a) => { all = ids(a); });
  box.hold("c", msg("mine", 1));
  box.take("c", [msg("theirs", 2)], []);
  assert.deepEqual(all, { c: "mine,theirs" }, "this tab's own was never stored: it isn't dropped for that");
  const flushing = box.flush("c").catch(() => {});
  box.take("c", [msg("theirs", 2)], ["mine"]);
  fail(new Error("down"));
  await flushing;
  assert.deepEqual(all, { c: "theirs" });
});

test("a message that can't get through waits twice as long each time, holds up no other, and starts afresh on a reconnect", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"] });
  const tries = [];
  const start = Date.now();
  let left = ["stuck", "fine"], is = "later";
  const sender = createSender(() => left, async (id) => {
    tries.push([id, (Date.now() - start) / 1000]);
    if (id === "stuck") throw new Error("no");
    left = left.filter((x) => x !== id);
    return true;
  }, () => is);
  const pass = async (s) => { for (let i = 0; i < s; i++) { t.mock.timers.tick(1000); await new Promise((r) => setImmediate(r)); } };
  await sender.run();
  await pass(1200);
  assert.deepEqual(tries, [["stuck", 0], ["fine", 0], ...[2, 6, 14, 30, 62, 126, 254, 494, 734, 974].map((s) => ["stuck", s])]);
  tries.length = 0;
  await sender.fresh();
  await pass(5);
  assert.deepEqual(tries.map(([, s]) => s), [1200, 1202]);
  left = ["stuck", "fine"];
  tries.length = 0;
  is = "down";
  await sender.fresh();
  await pass(1200);
  assert.equal(tries.length, 1, "with the link down nothing is tried, the next one neither");
  is = "no";
  await sender.fresh();
  await pass(1200);
  assert.deepEqual(tries.map(([id]) => id), ["stuck", "stuck", "fine"], "one refused is not sent again by itself, and the next still goes");
});

/** Storage two tabs share: each write tells the other tab, as a browser does. */
function storage(room = Infinity) {
  const disk = new Map();
  const heard = [];
  const tell = (key, oldValue, newValue) => heard.forEach((f) => f({ key, oldValue, newValue }));
  globalThis.addEventListener = (_, f) => void heard.push(f);
  globalThis.removeEventListener = (_, f) => void heard.splice(heard.indexOf(f), 1);
  globalThis.localStorage = {
    getItem: (k) => disk.get(k) ?? null,
    setItem: (k, v) => {
      const used = [...disk].reduce((n, [key, was]) => n + (key === k ? 0 : was.length), v.length);
      if (used > room) throw new Error("full");
      const was = disk.get(k) ?? null; disk.set(k, v); tell(k, was, v);
    },
    removeItem: (k) => { const was = disk.get(k); if (disk.delete(k)) tell(k, was, null); },
    key: (i) => [...disk.keys()][i] ?? null, get length() { return disk.size; },
  };
  return disk;
}
const { keepUnsent, readUnsent, watchUnsent, clearUnsent } = await import("../src/lib/unsentStore.ts");
const held = (text, at, more) => ({ text, at, opts: { clientId: text }, ...more });

test("each chat's held messages have their own place, and another tab hears which are gone", () => {
  storage();
  const heard = [];
  const off = watchUnsent((id, now, gone) => heard.push([id, now.map((m) => m.text).join(), gone.join()]));
  const hello = held("hello", 5), other = held("other", 6);
  keepUnsent("a", [hello], [], true);
  keepUnsent("b", [other], [], true);
  assert.deepEqual(readUnsent(9), { a: [hello], b: [other] });
  keepUnsent("a", [held("from another tab", 7)], [], true);
  assert.deepEqual(ids(readUnsent(9)).a, "hello,from another tab", "a tab that doesn't hold the first leaves it");
  keepUnsent("a", [], ["hello", "from another tab"], true);
  assert.deepEqual(readUnsent(9), { b: [other] }, "one sent leaves the other chat's");
  assert.deepEqual(heard, [["a", "hello", ""], ["b", "other", ""], ["a", "hello,from another tab", ""], ["a", "", "hello,from another tab"]]);
  off();
  assert.deepEqual(readUnsent(31 * 24 * 3600_000), {}, "a month on, nobody is waiting for it");
});

test("a locked chat's message leaves the device, and another tab doesn't take it for sent", () => {
  const disk = storage();
  const gone = [];
  const off = watchUnsent((_, __, ids) => gone.push(...ids));
  keepUnsent("c", [held("secret", 5, { opts: { clientId: "id" } })], [], true);
  keepUnsent("c", [held("secret", 5, { opts: { clientId: "id" } })], [], false);
  assert.ok(![...disk.values()].join().includes("secret"));
  assert.deepEqual([readUnsent(9), gone], [{}, []]);
  off();
});

test("one big message doesn't push the small ones out", () => {
  const disk = storage(560);
  const big = (text) => held(text, 5, { parts: "x".repeat(150), attachments: ["x".repeat(150)] });
  keepUnsent("big", [big("big")], [], true);
  keepUnsent("s1", [held("small", 6)], [], true);
  assert.equal(readUnsent(9).big[0].parts.length, 150);
  keepUnsent("big2", [big("big2")], [], true);
  assert.ok(readUnsent(9).s1, "the small one stays");
  for (let i = 2; i < 6; i++) keepUnsent(`s${i}`, [held("small", 6)], [], true);
  assert.deepEqual(Object.keys(readUnsent(9)).filter((k) => k[0] === "s").sort(), ["s1", "s2", "s3", "s4", "s5"]);
  keepUnsent("s1", [held("small", 6), held("x".repeat(900), 7)], [], true);
  assert.equal(ids(readUnsent(9)).s1, "small", "one too big for the room doesn't take the one beside it along");
  disk.set("ui.unsent.odd", "not json");
  assert.equal(readUnsent().odd, undefined);
});

test("what is sent is kept first, and says its files are gone for editing", () => {
  storage(100);
  keepUnsent("a", [held("pic", 5, { attachments: ["x".repeat(100)] })], [], true);
  assert.deepEqual(readUnsent(9), { a: [held("pic", 5, { filesGone: true })] });
});

test("signing out leaves nothing that was typed: held messages, drafts, a file's edit", async () => {
  const disk = storage();
  const { keepDraft, clearDrafts } = await import("../src/lib/drafts.ts");
  const heard = [];
  const off = watchUnsent((...said) => heard.push(said));
  keepUnsent("a", [held("hello", 5)], [], true);
  for (const id of ["a", "home", "file:/x/y.txt"]) keepDraft(id, "words");
  await new Promise((r) => setTimeout(r, 450));
  keepDraft("late", "still waiting for its moment");
  assert.equal(disk.size, 4);
  clearDrafts();
  clearUnsent();
  await new Promise((r) => setTimeout(r, 450));
  assert.equal(disk.size, 0);
  assert.deepEqual(heard.at(-1), ["a", [], ["hello"]], "this window lets go of it too");
  off();
  const { readFileSync } = await import("node:fs");
  assert.match(readFileSync(new URL("../src/lib/remote/transport.ts", import.meta.url), "utf8"), /signOutThisBrowser[\s\S]{0,700}clearDrafts\(\);\s+clearUnsent\(\);/);
});

test("a chat's words may be kept unless it is under a lock, also when the list can't be read after a reload", async () => {
  storage();
  const { keepable, rememberLocked } = await import("../src/lib/chatLock.ts");
  const chats = [{ id: "a" }, { id: "l", lockKind: "app" }, { id: "under", parentChatId: "l" }];
  const may = (list) => ["a", "l", "under", "gone"].map((id) => keepable(list, id));
  rememberLocked(chats);
  assert.deepEqual(may(chats), [true, false, false, true]);
  assert.deepEqual(may([]), [true, false, false, true]);
  rememberLocked([{ id: "a" }, { id: "l" }, { id: "under", parentChatId: "l" }]);
  assert.deepEqual(may([]), [true, true, true, true], "its lock was taken off");
});

test("a message sent by hand is waited for when its next try falls due, not asked after without a pause", async () => {
  let tries = 0, land, away = false;
  const sender = createSender(() => ["c"], (id) => {
    tries++;
    if (away) return Promise.resolve(false); // as the outbox answers for one on its way
    away = true;
    return new Promise((r) => { land = () => { away = false; r(true); }; });
  }, () => "later", 20, 40);
  sender.soon("c");
  const byHand = sender.one("c"); // Send now, a slow upload
  await new Promise((r) => setTimeout(r, 200));
  land();
  assert.equal(await byHand, true);
  assert.ok(tries < 10, `${tries} tries in 200 ms`);
});
