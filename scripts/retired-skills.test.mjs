// frontend-design stops being a default (0.23.3): an unedited copy goes, an edited one stays, and no seed brings it back.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { refreshDefaultSkills, retireDefaultSkills, skillHash, RETIRED_SKILLS } from "../src/lib/retiredSkills.ts";

test("only a copy matching a shipped version is removed", async () => {
  const shipped = { id: "a", name: "old-skill", description: "Use when x.", content: "# Body" };
  const table = { "old-skill": [await skillHash(shipped.description, shipped.content)] };
  const edited = { ...shipped, id: "b", content: "# Body, mine" };
  const other = { ...shipped, id: "c", name: "kept" };
  const gone = [];
  const n = await retireDefaultSkills([shipped, edited, other], async (id) => gone.push(id), table);
  assert.equal(n, 1);
  assert.deepEqual(gone, ["a"]);
});

test("frontend-design is retired and no longer seeded", () => {
  assert.equal(RETIRED_SKILLS["frontend-design"].length, 1);
  const src = readFileSync(new URL("../src/lib/defaultSkills.ts", import.meta.url), "utf8");
  assert.doesNotMatch(src, /name: "frontend-design"/);
  assert.match(readFileSync(new URL("../src/lib/seedVersions.ts", import.meta.url), "utf8"), /SKILL_SEED_VERSION = 7/);
});

test("an unedited older copy gets the new text and keeps its switch; an edited one stays", async () => {
  const old = { id: "a", name: "s", description: "d", content: "# Old", enabled: false };
  const table = { s: [await skillHash("d", "# Old")] };
  const saved = [];
  const n = await refreshDefaultSkills([old, { ...old, id: "b", content: "# Mine" }], [{ name: "s", description: "d2", content: "# New" }], async (s) => saved.push(s), table);
  assert.equal(n, 1);
  assert.deepEqual(saved, [{ ...old, description: "d2", content: "# New" }]);
});

test("about-this-app's description is short and still names what loads it (T493)", () => {
  const src = readFileSync(new URL("../src/lib/defaultSkills.ts", import.meta.url), "utf8");
  const from = src.indexOf("description:", src.indexOf('name: "about-this-app"'));
  const said = [...src.slice(from, src.indexOf("content:", from)).matchAll(/"((?:[^"\\]|\\.)*)"/g)].map((m) => JSON.parse(m[0])).join("");
  assert.ok(said.split(/\s+/).length <= 40, said);
  for (const words of ["MultiZone", "this app", "this harness", "set up a project for me", "which zone should answer this", "read that file"]) assert.ok(said.includes(words), words);
});
