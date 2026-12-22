import test from "node:test";
import assert from "node:assert/strict";
import { createOutbox } from "../src/lib/outbox.ts";

const join = (a, b) => a + "+" + b;

test("a message held while a flush is in flight survives that flush failing", async () => {
  let fail;
  const seen = [];
  const box = createOutbox(() => new Promise((_, rej) => { fail = rej; }), (i) => seen.push({ ...i }), join);
  box.hold("c", "one");
  const flushing = box.flush("c").catch(() => "failed");
  box.hold("c", "two");
  fail(new Error("down"));
  assert.equal(await flushing, "failed");
  assert.equal(seen.at(-1).c, "one+two");
});

test("a dropped chat keeps nothing", () => {
  let last;
  const box = createOutbox(async () => {}, (i) => { last = i; }, join);
  box.hold("c", "one");
  box.drop("c");
  assert.deepEqual(last, {});
});

test("a reload finds every message not known to have gone, the one on its way too", async () => {
  let all, done;
  const box = createOutbox(() => new Promise((ok) => { done = ok; }), (_, id, held) => { all = { ...all, [id]: held }; }, join, { old: "from before" });
  box.again();
  box.hold("c", "one");
  assert.deepEqual(all, { old: "from before", c: "one" });
  const flushing = box.flush("c");
  box.hold("c", "two");
  assert.equal(all.c, "one+two");
  done();
  await flushing;
  assert.deepEqual(all, { old: "from before", c: "two" });
});

test("one sent or dropped in another tab while this one sends it does not come back", async () => {
  let fail;
  const seen = [];
  const box = createOutbox(() => new Promise((_, no) => { fail = no; }), (i) => seen.push({ ...i }), join);
  for (const [other, left] of [[null, {}], ["one+two", { c: "one+two" }]]) {
    box.hold("c", "one");
    const flushing = box.flush("c").catch(() => {});
    box.take("c", other);
    fail(new Error("down"));
    await flushing;
    assert.deepEqual(seen.at(-1), left);
    box.drop("c");
  }
});

/** Storage two tabs share: each write tells the other tab, as a browser does. */
function storage(room = Infinity) {
  const disk = new Map();
  const heard = [];
  const tell = (key, newValue) => heard.forEach((f) => f({ key, newValue }));
  globalThis.addEventListener = (_, f) => void heard.push(f);
  globalThis.removeEventListener = (_, f) => void heard.splice(heard.indexOf(f), 1);
  globalThis.localStorage = {
    getItem: (k) => disk.get(k) ?? null,
    setItem: (k, v) => {
      const used = [...disk].reduce((n, [key, was]) => n + (key === k ? 0 : was.length), v.length);
      if (used > room) throw new Error("full");
      disk.set(k, v); tell(k, v);
    },
    removeItem: (k) => { if (disk.delete(k)) tell(k, null); },
    key: (i) => [...disk.keys()][i] ?? null, get length() { return disk.size; },
  };
  return disk;
}
const { keepUnsent, readUnsent, watchUnsent, clearUnsent } = await import("../src/lib/unsentStore.ts");

test("each chat's held message has its own place, and another tab hears when it is gone", () => {
  storage();
  const heard = [];
  const off = watchUnsent((id, item) => heard.push([id, item]));
  keepUnsent("a", { text: "hello", at: 5 }, "open");
  keepUnsent("b", { text: "other", at: 6 }, "open");
  assert.deepEqual(readUnsent(9), { a: { text: "hello", at: 5 }, b: { text: "other", at: 6 } });
  keepUnsent("a", undefined, "open");
  assert.deepEqual(readUnsent(9), { b: { text: "other", at: 6 } }, "one sent leaves the other chat's");
  assert.deepEqual(heard, [["a", { text: "hello", at: 5 }], ["b", { text: "other", at: 6 }], ["a", null]]);
  off();
  assert.deepEqual(readUnsent(31 * 24 * 3600_000), {}, "a month on, nobody is waiting for it");
});

test("a locked chat's message leaves the device; one whose lock isn't known yet is not put there", () => {
  const disk = storage();
  const heard = [];
  const off = watchUnsent((id, item) => heard.push([id, item]));
  keepUnsent("new", { text: "secret?", at: 5 }, "unknown");
  assert.equal(disk.size, 0);
  keepUnsent("c", { text: "secret", at: 5 }, "open");
  keepUnsent("c", { text: "secret", at: 5 }, "unknown");
  assert.deepEqual(readUnsent(9), { c: { text: "secret", at: 5 } }, "one kept before stays until its lock is known");
  keepUnsent("c", { text: "secret", at: 5 }, "locked");
  assert.ok(![...disk.values()].join().includes("secret"));
  assert.deepEqual(readUnsent(9), {});
  assert.equal(heard.length, 1, "it is still held: another tab must not take it for sent");
  off();
});

test("one big message doesn't push the small ones out", () => {
  const disk = storage(400);
  const big = { text: "big", at: 5, parts: "x".repeat(150), attachments: ["x".repeat(150)] };
  keepUnsent("big", big, "open");
  keepUnsent("s1", { text: "small", at: 6 }, "open");
  assert.equal(readUnsent(9).big.parts.length, 150);
  keepUnsent("big2", { ...big, text: "big2" }, "open");
  assert.deepEqual(readUnsent(9).big2, undefined, "no room for a second, and the small one stays");
  assert.ok(readUnsent(9).s1);
  assert.equal(readUnsent(9).big.filesGone, true, "it gave up its files for editing, not itself");
  for (let i = 2; i < 10; i++) keepUnsent(`s${i}`, { text: "small", at: 6 }, "open");
  assert.deepEqual(Object.keys(readUnsent(9)).sort(), ["s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9"]);
  keepUnsent("s1", { text: "x".repeat(500), at: 6 }, "open");
  assert.equal(readUnsent(9).s1, undefined, "an older message is not left to be sent instead");
  disk.set("ui.unsent.odd", "not json");
  assert.equal(readUnsent().odd, undefined);
});

test("what is sent is kept first, and says its files are gone for editing", () => {
  storage(100);
  keepUnsent("a", { text: "pic", at: 5, attachments: ["x".repeat(100)] }, "open");
  assert.deepEqual(readUnsent(9), { a: { text: "pic", at: 5, filesGone: true } });
});

test("signing out leaves nothing that was typed: held messages, drafts, a file's edit", async () => {
  const disk = storage();
  const { keepDraft, clearDrafts } = await import("../src/lib/drafts.ts");
  const heard = [];
  const off = watchUnsent((id, item) => heard.push([id, item]));
  keepUnsent("a", { text: "hello", at: 5 }, "open");
  for (const id of ["a", "home", "file:/x/y.txt"]) keepDraft(id, "words");
  await new Promise((r) => setTimeout(r, 450));
  keepDraft("late", "still waiting for its moment");
  assert.equal(disk.size, 4);
  clearDrafts();
  clearUnsent();
  await new Promise((r) => setTimeout(r, 450));
  assert.equal(disk.size, 0);
  assert.deepEqual(heard.at(-1), ["a", null], "this window lets go of it too");
  off();
  const { readFileSync } = await import("node:fs");
  assert.match(readFileSync(new URL("../src/lib/remote/transport.ts", import.meta.url), "utf8"), /signOutThisBrowser[\s\S]{0,700}clearDrafts\(\);\s+clearUnsent\(\);/);
});

test("a chat's words may be kept only when the list says it has no lock over it", async () => {
  const { keepable } = await import("../src/lib/chatLock.ts");
  const chats = [{ id: "a" }, { id: "l", lockKind: "app" }, { id: "under", parentChatId: "l" }];
  assert.deepEqual(["a", "l", "under", "gone"].map((id) => keepable(chats, id)), ["open", "locked", "locked", "unknown"]);
  assert.equal(keepable([], "a"), "unknown");
});
