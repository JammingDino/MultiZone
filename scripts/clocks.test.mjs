// Times as the computer writes them, and days as its own calendar has them (T363).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { atTime } from "../src/lib/automationRows.ts";

test("a clock's time is written as this computer writes times", () => {
  const seven = new Date(2000, 0, 1, 19, 5).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  assert.equal(atTime("19:05"), seven);
  assert.equal(atTime("nonsense"), "nonsense");
});

test("a settings backup is named after today here, not in London", () => {
  assert.match(readFileSync(new URL("../src/components/Settings/tabs/DataTab.tsx", import.meta.url), "utf8"), /const stamp = dayKey\(Date\.now\(\)\)/);
});

test("find keeps each mark on its letter, however an accent was typed", async () => {
  const { foundIn, splitAtFound, fold } = await import("../src/lib/foldText.ts");
  const { findHits } = await import("../src/lib/chatFind.ts");
  const typed = "Un Cafe\u0301 noir, CAFÉ crème";
  assert.deepEqual(foundIn(typed, ["café"]).map(([a, b]) => typed.slice(a, b)), ["Cafe\u0301", "CAFÉ"]);
  assert.equal(findHits([typed], "cafe\u0301").length, 2);
  assert.deepEqual(splitAtFound("İstanbul", ["stan"]), ["İ", "stan", "bul"]);
  assert.deepEqual(foundIn("がっこう", ["か"]), [], "が is not か");
  assert.deepEqual(foundIn("か\u3099っこう", ["が"]), [[0, 2]]);
  assert.equal(fold("한국어"), "한국어");
});

test("find takes ё for е, but й for no other letter, as the search of all chats does", async () => {
  const { foundIn, fold } = await import("../src/lib/foldText.ts");
  const found = (text, word) => foundIn(text, [word]).map(([a, b]) => text.slice(a, b));
  assert.deepEqual(found("Ещё раз, еще, ЕЩЕ\u0308", "еще"), ["Ещё", "еще", "ЕЩЕ\u0308"]);
  assert.deepEqual(found("еще", "ещё"), ["еще"]);
  assert.deepEqual(found("мой и мои", "мой"), ["мой"]);
  assert.deepEqual(found("мои\u0306 и мои", "мой"), ["мои\u0306"], "typed as two");
  assert.deepEqual(found("за\u0301мок", "замок"), ["за\u0301мок"], "a stress mark is no letter");
  assert.equal(fold("Café Їжак"), "cafe їжак");
});

test("a file name is one Windows takes, in any script, and one title makes one name", async () => {
  const { fileSlug, fileBase } = await import("../src/lib/exportText.ts");
  assert.deepEqual(["CON", "lpt1", "Contents", "Cafe\u0301"].map((t) => fileSlug(t, "chat")), ["_con", "_lpt1", "contents", "café"]);
  assert.deepEqual(["❤\ufe0f Recipes", "👨‍👩‍👧 🏳\ufe0f‍🌈", "น้ำ ❤\ufe0f"].map((t) => fileSlug(t, "chat")), ["recipes", "chat", "น้ำ"]); // T381
  assert.deepEqual(["東京の地図", "نص: عربي?", "nul.v2", "  ", "plan. . "].map((t) => fileBase(t, "board")), ["東京の地図", "نص- عربي-", "_nul.v2", "board", "plan"]);
  const long = fileBase("ก".repeat(200), "board");
  assert.ok(Buffer.byteLength(long) <= 200 && long.length > 50);
});

test("the keys an input method is using stay with it", async () => {
  const { imeKey } = await import("../src/lib/keyboard.ts");
  for (const key of ["Enter", "Escape", "ArrowDown", "Tab"]) assert.equal(imeKey({ key, isComposing: true }), true, key);
  assert.equal(imeKey({ key: "Escape", keyCode: 229 }), true);
  assert.equal(imeKey({ key: "Escape", keyCode: 27 }), false);
  assert.equal(imeKey({ key: "a", isComposing: true }), false);
});

test("editing a reading sends only what was typed over, so another window's change stays", async () => {
  const { readingChanges } = await import("../src/lib/notebookCard.ts");
  const was = { time: "1:05", label: "pH", value: "7.2", unit: "" };
  assert.deepEqual(readingChanges({ ...was, value: "7,4" }, was, 7.4, 65000), { value: 7.4 });
  assert.deepEqual(readingChanges({ ...was, time: "" }, was, 7.2, null), { clearMs: true });
});

test("after a gap the page's own row is read again before a switch writes it", () => {
  const app = readFileSync(new URL("../src/store/app.ts", import.meta.url), "utf8");
  assert.match(app.slice(app.indexOf("async resyncAfterReconnect()")).slice(0, 1400), /loadUiRow\(api\)/);
});

test("find reads a Greek word in capitals and a Korean one typed as its parts, beside an accent of two characters", async () => {
  const { foundIn } = await import("../src/lib/foldText.ts");
  for (const [text, word] of [["cafe\u0301 ΟΔΟΣ", "ΟΔΟΣ"], ["cafe\u0301 ΟΔΟΣ", "οδος"], ["사진 한국어".normalize("NFD"), "한국어"]])
    assert.deepEqual(foundIn(text, [word]).map(([a, b]) => text.slice(a, b).normalize("NFC").toUpperCase()), [word.toUpperCase()], word);
});
