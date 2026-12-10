// Finding text on a PDF page (`src/lib/pdfSearch.ts`).
import test from "node:test";
import assert from "node:assert/strict";
import { findInItems } from "../src/lib/pdfSearch.ts";

const item = (str, x, y) => ({ str, transform: [10, 0, 0, 10, x, y], width: str.length * 5, height: 10 });

test("hits are found case-insensitively, each with its box on the page", () => {
  const items = [item("The Quick brown fox", 100, 700), item("quick again", 100, 650)];
  const hits = findInItems(items, "QUICK", 600, 800, 3);
  assert.equal(hits.length, 2);
  assert.equal(hits[0].page, 3);
  const r = hits[0].rects[0];
  assert.ok(Math.abs(r.x - (100 + 4 * 5) / 600) < 1e-9);
  assert.ok(Math.abs(r.w - 25 / 600) < 1e-9);
  assert.ok(r.y > 0 && r.y < 800 / 800);
});

test("a phrase across two items is one hit with two boxes; nothing found is empty", () => {
  const items = [item("hello wor", 10, 100), item("ld again", 10, 80)];
  const hits = findInItems(items, "wor ld", 600, 800, 1);
  assert.equal(hits.length, 1);
  assert.equal(hits[0].rects.length, 2);
  assert.deepEqual(findInItems(items, "zzz", 600, 800, 1), []);
  assert.deepEqual(findInItems(items, "  ", 600, 800, 1), []);
});
