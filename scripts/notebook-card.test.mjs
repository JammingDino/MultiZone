import test from "node:test";
import assert from "node:assert/strict";
import * as N from "../src/lib/notebookCard.ts";
import { lookColours, paletteOf, SPEAKERS } from "../src/lib/gridTheme.ts";
import { contrast } from "../src/lib/color.ts";

const said = (start, end, speaker, text = "words said here") => ({ start, end, speaker, name: `S${speaker}`, text });
const lines = [said(0, 4000, 0), said(4000, 5000, 1, "The seal kit, on Friday."), said(8000, 10_000, 1, "Is it the same SEAL as before?")];

test("the strip: who spoke most in each part, quiet where nobody did, and a line of a length unknown breaks nothing", () => {
  const s = N.stripOf(lines, 10_000, 5);
  assert.deepEqual(s.map((b) => b.who), [0, 0, 1, -1, 1]);
  assert.ok(s[3].much === 0 && s.every((b) => b.much >= 0 && b.much <= 1) && Math.max(...s.map((b) => b.much)) === 1);
  assert.deepEqual(N.stripOf([said(0, 9000, 2)], 0, 3).map((b) => b.who).length, 3);
  assert.deepEqual(N.keptStrip([0, 0, 1, -1], 8).map((b) => b.who), [0, 0, 0, 0, 1, 1, -1, -1]);
  assert.equal([...N.stripPaths(s, 30).keys()].sort().join(), "-1,0,1");
});

test("who says what at a moment: the line then, in a silence the one before it", () => {
  assert.deepEqual([0, 3999, 4000, 7000, 8000, 99_000].map((ms) => N.lineAt(lines, ms)), [0, 0, 1, 1, 2, 2]);
  assert.equal(N.lineAt([said(500, 900, 0)], 0), 0);
  assert.equal(N.lineAt([], 5), -1);
  assert.equal(N.momentAt(50, 200, 60_000), 15_000);
  assert.equal(N.momentAt(-9, 200, 60_000), 0);
});

test("a passage found in Everything opens at the line that says it, not at the passage's first line", () => {
  assert.equal(N.saidAt(lines, ["seal", "friday"]), 4000);
  assert.equal(N.saidAt(lines, ["seal"], 5000), 8000, "the first from where the passage starts");
  assert.equal(N.saidAt(lines, ["kit"], 8000), 4000, "or before it");
  assert.equal(N.saidAt(lines, ["budget"]), undefined, "said only in the write-up: just the card");
  assert.equal(N.saidAt([], ["seal"], 7), 7);
});

test("a to-do's time: a year half typed is no moment to remind at", () => {
  assert.equal(N.momentOf("2027-01-15T09:30"), new Date(2027, 0, 15, 9, 30).getTime());
  for (const half of ["", "0002-01-15T09:30", "0202-01-15T09:30"]) assert.equal(N.momentOf(half), null, half);
});

test("search: whatever the case, and with signs a pattern would read", () => {
  assert.deepEqual(N.findLines(lines, "seal"), [1, 2]);
  assert.deepEqual(N.findLines(lines, "  "), []);
  assert.deepEqual(N.findLines([{ text: "2.1 bar (low)" }, { text: "231 bar" }], "2.1 bar ("), [0]);
  assert.deepEqual(N.splitFound("The seal, the Seal.", "seal"), ["The ", "seal", ", the ", "Seal", "."]);
});

test("a board's older notebooks get a card, one that had it or has it never again", () => {
  const all = [{ id: "a", carded: false }, { id: "b", carded: true }, { id: "c", carded: false }];
  assert.deepEqual(N.cardless(all, [{ t: "notebook", notebook: "c", x: 0, y: 0, w: 1, h: 1 }]).map((n) => n.id), ["a"]);
  assert.deepEqual(N.cardless([{ id: "a" }], []), [], "a computer on an older version, which has no cards");
  const at = (id, pg) => ({ t: "notebook", notebook: "a", id, ...(pg && { pg }), x: 0, y: 0, w: 1, h: 1 });
  assert.equal(N.cardOf([at("1"), at("2", "p2")], "a", "p2").id, "2");
  assert.equal(N.cardOf([at("1")], "a", "p2").id, "1");
});

test("a list's rows: where each is as the heights come in", () => {
  const r = new N.RowHeights([10, 10, 10, 10]);
  assert.deepEqual([r.total, r.at(0), r.at(9), r.at(10), r.at(999)], [40, 0, 0, 1, 3]);
  assert.ok(r.set(1, 30) && !r.set(1, 30.2));
  assert.deepEqual([r.top(1), r.top(2), r.total, r.at(35)], [10, 40, 60, 1]);
  assert.equal(new N.RowHeights([]).total, 0);
});

test("pins too close to press apart are one, and the write-up says itself in a line", () => {
  const e = (id, ms, photo = false) => ({ id, ms, photo });
  assert.deepEqual(N.pinsOf([e("b", 51_000, true), e("a", 50_000), e("c", 90_000), e("d", null)], 100_000, 200).map((p) => [p.ids.join(""), p.photo]), [["ab", true], ["c", false]]);
  assert.equal(N.gist("Seal kit to change on Friday. Then run it.", 3), "Seal kit to change on Friday. 3 to-dos.");
  assert.equal(N.gist("No stop here", 1), "No stop here. 1 to-do.");
  assert.equal(N.gist("", 0), "");
  assert.deepEqual([30_000, 42 * 60_000, 65 * 60_000, 120 * 60_000].map(N.lasts), ["30 s", "42 min", "1 h 5 min", "2 h"]);
});

test("each speaker's colour shows on the strip and their name reads, in every look, dark and light", () => {
  for (const mode of ["dark", "light"]) for (const look of ["chat", "glance", "ledger", "colour"]) for (const accent of ["#7b6cd9", "#f5a623", "#0b7285"]) {
    const c = lookColours(look, paletteOf({ mode, accent }));
    assert.equal(c.speakers.length, SPEAKERS.length);
    for (const s of c.speakers) assert.ok(contrast(s.fill, c.note) >= 3 && contrast(s.ink, c.note) >= 4.5 && contrast(s.ink, c.noteRow) >= 4.5, `${mode} ${look} ${accent} ${JSON.stringify(s)}`);
    assert.ok(contrast(c.noteMute, c.note) >= 4.5 && contrast(c.noteMute, c.noteRow) >= 4.5);
  }
});

test("a reading added though no answer came leaves the box, and what else is in it stays (T343)", () => {
  const tried = [{ id: "a", text: "pH 7.2", of: "" }, { id: "b", text: "14.3 V", of: "" }];
  assert.equal(N.addedAfterAll("pH 7.2", tried, [{ id: "x" }]), null, "none of them is there");
  assert.deepEqual(N.addedAfterAll("pH 7.2", tried.slice(0, 1), [{ id: "a" }]), { typed: "", tried: [] });
  assert.deepEqual(N.addedAfterAll("14.3 V pH 7.2 and more", tried, [{ id: "a" }]), { typed: "14.3 V  and more", tried: [tried[1]] });
  assert.equal(N.addedAfterAll("pH 7.3", tried, [{ id: "a" }]).typed, "pH 7.3", "put right meanwhile: not taken away");
});
