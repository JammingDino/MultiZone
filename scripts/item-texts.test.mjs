// What a pack or a library zone brings can be read whole before it goes in.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { isWhole, zoneTexts } from "../src/lib/itemTexts.ts";

test("a text counts as shown only when all of it is in the line", () => {
  assert.ok(isWhole("Be brief.\n\nBe kind.", "2 tools · Be brief. Be kind."));
  assert.ok(isWhole("", ""));
  assert.ok(!isWhole("Be brief. Then more", "2 tools · Be brief. Then…"));
  assert.ok(!isWhole(`Be brief.${"\n".repeat(9000)}Then more`, "Be brief."), "words far below");
  assert.ok(!isWhole("Be brief.\u200b", "Be brief."), "a character that doesn't show");
});

test("a library zone's texts are its instructions and its own words for its tools", () => {
  const config = JSON.stringify({ tool_descriptions: { write: "Writes a file." }, read_only: true });
  assert.deepEqual(zoneTexts({ systemPrompt: "Be brief.", toolConfig: config }), [{ name: "Instructions", text: "Be brief." }, { name: "What it is told about write", text: "Writes a file." }]);
  for (const toolConfig of ["", "{", "null", "[]", "{}"]) assert.deepEqual(zoneTexts({ systemPrompt: null, toolConfig }), [], toolConfig);
});

test("every preview shows its items through the one component", () => {
  const read = (f) => readFileSync(new URL(`../src/components/${f}`, import.meta.url), "utf8");
  const library = read("Zones/PackLibrary.tsx");
  assert.match(read("Settings/PacksSection.tsx"), /<PackItems preview=\{pending\.preview\} \/>/);
  assert.match(library, /<PackItems key=\{install\.preview\.hash\} preview=\{install\.preview\} \/>/);
  assert.equal(library.match(/<LongText /g)?.length, 2, "an install's items and an update's");
  assert.match(read("Zones/ZoneLibrary.tsx"), /<LongText /);
});
