// Names and words people really have: cut off, accented, long, right to left (T361).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fold } from "../src/lib/foldText.ts";
import { nameWhole } from "../src/lib/fullNames.ts";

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

test("a long word wraps instead of running out of its box, and a list item sits by its bullet", () => {
  const css = read("src/styles.css");
  assert.match(css, /\nbody \{[^}]*overflow-wrap: break-word;/);
  assert.match(css, /:is\(ul, ol\):dir\(rtl\) > li \{ text-align: right; \}/);
});
