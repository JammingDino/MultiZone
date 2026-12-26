// Names and words people really have: cut off, accented, long, right to left (T361).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fold } from "../src/lib/foldText.ts";
import { nameWhole, showFullNames } from "../src/lib/fullNames.ts";
import { cardsByDay } from "../src/lib/goals.ts";
import { formatTokens } from "../src/lib/format.ts";

const read = (p) => readFileSync(new URL("../" + p, import.meta.url), "utf8");

test("an accent typed as two characters is the same letter, and Japanese marks stay", () => {
  assert.equal(fold("Cafe\u0301 RE\u0301SUME\u0301"), fold("café résumé"));
  assert.equal(fold("Zürich"), "zurich");
  assert.notEqual(fold("が"), fold("か"));
});

const el = (over = {}) => ({ scrollWidth: 300, clientWidth: 100, scrollHeight: 20, clientHeight: 20, textContent: "A long name", title: "", parentElement: null, dataset: {},
  closest() { return this.title ? this : null; }, removeAttribute() { this.title = ""; }, ...over });
const ellipsis = () => ({ textOverflow: "ellipsis", webkitLineClamp: "none" });

test("a cut name is whole on hover, and only then", () => {
  const cut = el();
  nameWhole(cut, ellipsis);
  assert.equal(cut.title, "A long name");
  cut.textContent = "Short"; cut.scrollWidth = 90; // the row was reused
  nameWhole(cut, ellipsis);
  assert.equal(cut.title, "");
  const named = el({ title: "Its own words" });
  nameWhole(named, ellipsis);
  assert.equal(named.title, "Its own words");
});

test("the whole name goes as soon as its element says something else, or the pointer is elsewhere", () => {
  let over, changed;
  globalThis.HTMLElement = Object;
  globalThis.getComputedStyle = ellipsis;
  globalThis.addEventListener = (_type, f) => { over = f; };
  globalThis.MutationObserver = class { constructor(f) { changed = f; } observe() {} disconnect() {} };
  showFullNames();
  const a = el(), b = el({ textContent: "Another name" });
  over({ pointerType: "mouse", target: a });
  assert.equal(a.title, "A long name");
  over({ pointerType: "mouse", target: b });
  assert.deepEqual([a.title, b.title], ["", "Another name"]);
  changed(); // the row says something else now, under a pointer that stands still
  assert.equal(b.title, "");
});

test("a long word wraps instead of running out of its box, and a list item sits by its bullet", () => {
  const css = read("src/styles.css");
  assert.match(css, /\nbody \{[^}]*overflow-wrap: break-word;/);
  assert.match(css, /:is\(ul, ol\):dir\(rtl\) > li \{ text-align: right; \}/);
});

test("yesterday is the day before, also on the 25-hour day the clocks go back", () => {
  process.env.TZ = "Pacific/Auckland";
  const card = { id: "c", createdAt: new Date(2026, 3, 4, 12).getTime() };
  assert.equal(cardsByDay([card], new Date(2026, 3, 5, 23, 30).getTime())[0].label, "Yesterday");
  const older = { id: "o", createdAt: new Date(2026, 8, 26, 12).getTime() }; // two days before, over the 23-hour day
  assert.notEqual(cardsByDay([older], new Date(2026, 8, 28, 0, 30).getTime())[0].label, "Yesterday");
});

test("a count just under a million or a billion is written with its next unit", () => {
  assert.deepEqual([999, 1000, 999_940, 999_999, 999_999_999, 1_000_000].map(formatTokens), ["999", "1k", "999.9k", "1m", "1b", "1m"]);
});
