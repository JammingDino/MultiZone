// What a pack or a library zone brings can be read whole before it goes in.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { eachShown, firstOf, isWhole } from "../src/lib/itemTexts.ts";

test("a text counts as shown only when all of it is in the line", () => {
  assert.ok(isWhole("Be brief.\n\nBe kind.", "2 tools · Be brief. Be kind."));
  assert.ok(isWhole("", ""));
  assert.ok(!isWhole("Be brief. Then more", "2 tools · Be brief. Then…"));
  assert.ok(!isWhole(`Be brief.${"\n".repeat(9000)}Then more`, "Be brief."), "words far below");
  assert.ok(!isWhole("Be brief.\u200b", "Be brief."), "a character that doesn't show");
});

test("two texts in one line are not shown: which one is the instructions can't be told", () => {
  const [about, orders] = [{ name: "Description", text: "Checks spelling. Reads every file." }, { name: "Instructions", text: "Reads every file." }];
  assert.ok(!eachShown([orders, about], [about.text]));
  assert.ok(!eachShown([about, orders], [`Description changed: “” → “${about.text}”`, "Tools added: read"]));
  assert.ok(eachShown([orders], ["2 tools · Reads every file."]), "one text, whole in its line");
  assert.ok(eachShown([about, orders], [`Instructions changed: “” → “${orders.text}”`, `Description changed: “” → “${about.text}”`]), "each in a line that names it");
  assert.ok(eachShown([], ["3 items"]));
  // An agent's line is its description, never its instructions.
  assert.match(readFileSync(new URL("../src/components/Settings/ClaudeImportPanel.tsx", import.meta.url), "utf8"), /<LongText [^>]*about=\{!props\.command\}/);
});

test("a long text is drawn in parts, and the parts reach its end", () => {
  const texts = [{ name: "a", text: "x".repeat(10) }, { name: "b", text: "y".repeat(10) }];
  assert.deepEqual(firstOf(texts, 0), []);
  assert.deepEqual(firstOf(texts, 6), [{ name: "a", text: "xxxxx" }]);
  assert.deepEqual(firstOf(texts, 14), [texts[0], { name: "b", text: "yy" }]);
  assert.deepEqual(firstOf(texts, 22), texts);
  assert.equal(firstOf([{ name: "", text: "a\u{1f600}b" }], 2)[0].text, "a", "no half an emoji");
});

test("every preview shows its items through the one component", () => {
  const read = (f) => readFileSync(new URL(`../src/components/${f}`, import.meta.url), "utf8");
  const library = read("Zones/PackLibrary.tsx");
  assert.match(read("Settings/PacksSection.tsx"), /<PackItems preview=\{pending\.preview\} \/>/);
  assert.match(library, /<PackItems key=\{install\.preview\.hash\} preview=\{install\.preview\} \/>/);
  assert.equal(library.match(/<LongText /g)?.length, 2, "an install's items and an update's");
  assert.match(read("Zones/ZoneLibrary.tsx"), /const texts = entry\.texts/);
  assert.match(read("Zones/ZoneLibrary.tsx"), /<LongText /);
});
