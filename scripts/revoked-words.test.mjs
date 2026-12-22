// A revoked phone clears what was typed for that computer; nothing else does.
import test from "node:test";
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
const held = (id) => ({ at: Date.now(), opts: { clientId: id } });
const later = () => new Promise((r) => setTimeout(r, 450));
const answer = (status, body) => new Response(body, { status });

async function typed() {
  disk.clear();
  computer = undefined;
  keepDraft("old", "from before owners were noted");
  computer = "a";
  keepDraft("chatA", "for a");
  keepUnsent("chatA2", [held("1")], [], true);
  keepDraft("home", "new chat on a");
  computer = "b";
  keepDraft("chatB", "for b");
  keepUnsent("chatB", [held("2")], [], true);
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
  keepUnsent("chatA2", [held("1")], [], true);
  await clearIfRevoked(answer(401, '{"error":"revoked"}'), "b");
  assert.deepEqual(Object.keys(readUnsent()), ["chatA2"]);
});
