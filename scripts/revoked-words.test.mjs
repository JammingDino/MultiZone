// A revoked phone clears what was typed for that computer; nothing else does.
import test, { mock } from "node:test";
import assert from "node:assert/strict";
const disk = new Map();
globalThis.localStorage = {
  getItem: (k) => disk.get(k) ?? null, setItem: (k, v) => void disk.set(k, v), removeItem: (k) => void disk.delete(k),
  key: (i) => [...disk.keys()][i] ?? null, get length() { return disk.size; },
};
globalThis.addEventListener = () => {};
const { draftOf, keepDraft } = await import("../src/lib/drafts.ts");
const { keepUnsent, readUnsent } = await import("../src/lib/unsentStore.ts");
const { setWordsOwner } = await import("../src/lib/wordsOwner.ts");
const { clearIfRevoked } = await import("../src/lib/revoked.ts");

let computer;
setWordsOwner(() => computer);
const held_ = (id) => ({ at: Date.now(), opts: { clientId: id } });
// The clock is the test's own: the hold passes at once, and exactly.
mock.timers.enable({ apis: ["setTimeout", "Date"], now: Date.now() });
const later = async () => mock.timers.tick(450);
const answer = (status, body) => new Response(body, { status });

async function typed() {
  disk.clear();
  computer = undefined;
  keepDraft("old", "from before owners were noted");
  computer = "a";
  keepDraft("chatA", "for a");
  keepUnsent("chatA2", [held_("1")], [], true);
  keepDraft("home", "new chat on a");
  computer = "b";
  keepDraft("chatB", "for b");
  keepUnsent("chatB", [held_("2")], [], true);
  await later();
  computer = "a";
  keepDraft("chatA3", "still being typed");
}

test("anything but the computer's own 'revoked' leaves every word", async () => {
  await typed();
  await later();
  const before = JSON.stringify([...disk]);
  for (const res of [answer(401, '{"error":"unauthorized"}'), answer(401, ""), answer(401, "<html>"), answer(403, '{"error":"revoked"}'), answer(500, '{"error":"revoked"}')]) {
    await clearIfRevoked(res, "b");
    assert.equal(JSON.stringify([...disk]), before);
  }
});

test("revoked: that computer's drafts and held messages go, the others' and unowned ones stay", async () => {
  await typed();
  computer = "a";
  await clearIfRevoked(answer(401, '{"error":"revoked"}'), "a");
  await later();
  assert.deepEqual(["chatA", "chatA3", "home", "chatB", "old"].map(draftOf), ["", "", "", "for b", "from before owners were noted"]);
  assert.deepEqual(Object.keys(readUnsent()), ["chatB"]);
});

test("a held message said again from another computer keeps its owner", async () => {
  await typed();
  computer = "b";
  keepUnsent("chatA2", [held_("1")], [], true);
  await clearIfRevoked(answer(401, '{"error":"revoked"}'), "b");
  assert.deepEqual(Object.keys(readUnsent()), ["chatA2"]);
});

const revoke = (c) => clearIfRevoked(answer(401, '{"error":"revoked"}'), c);

test("a draft belongs to the computer it was last edited for, and a remount is no edit", async () => {
  await typed();
  await later();
  computer = "b";
  keepDraft("home", "new chat on a, then b");
  keepDraft("chatA", "for a"); // the box mounting again with what it held
  await revoke("a");
  assert.deepEqual(["home", "chatA"].map(draftOf), ["new chat on a, then b", ""]);
  computer = undefined;
  keepDraft("home", "for this phone");
  await revoke("b");
  await later();
  assert.equal(draftOf("home"), "for this phone");
});

test("a file's edit moves with a real change only", async () => {
  await typed();
  computer = "a";
  keepDraft("file:x", () => "one");
  await later();
  computer = "b";
  keepDraft("file:x", () => "one");
  await later();
  await revoke("b");
  assert.equal(draftOf("file:x"), "one");
  computer = "b";
  keepDraft("file:x", () => "two");
  await later();
  await revoke("a");
  assert.equal(draftOf("file:x"), "two");
  await revoke("b"); // whose they are now: noted at all, and not only left alone
  assert.equal(draftOf("file:x"), "");
});

test("a chat's draft and its held message are owned apart", async () => {
  for (const [gone, draft, held] of [["a", "for b", []], ["b", "", ["c"]]]) {
    disk.clear();
    computer = "a";
    keepUnsent("c", [held_("1")], [], true);
    computer = "b";
    keepDraft("c", "for b");
    await later();
    await revoke(gone);
    assert.equal(draftOf("c"), draft, gone);
    assert.deepEqual(Object.keys(readUnsent()), held, gone);
    keepDraft("c", "");
  }
});

test("once a chat's held messages are gone, the next one is the computer's it is for", async () => {
  disk.clear();
  computer = "a";
  keepUnsent("c", [held_("1")], [], true);
  keepUnsent("c", [], ["1"], true);
  computer = "b";
  keepUnsent("c", [held_("2")], [], true);
  await revoke("a");
  assert.deepEqual(Object.keys(readUnsent()), ["c"]);
});
