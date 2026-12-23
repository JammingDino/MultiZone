// Rules a browser can file under what they are about, so that not every one is tried on every element (scripts/css-buckets.ts, T222).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { bucketed, outlineWord, TRELLIS_RESET } from "../scripts/css-buckets.ts";

test("a list in :where() or :is() becomes rules of their own, as heavy as before", () => {
  const same = (from, ...to) => assert.deepEqual(bucketed(from), to.length ? to : [from], from);
  same(':where(.t [data-p="a"], .t [data-p="b,c"]:hover)', ':where(.t [data-p="a"])', ':where(.t [data-p="b,c"]:hover)');
  same(":where(.a, .b)::after", ":where(.a)::after", ":where(.b)::after");
  same(".x > :is(.a, .b)[data-on]", ".x > .a[data-on]", ".x > .b[data-on]");
  same(".x :is(p, ul)", ".x p", ".x ul");
  same(":is(.a, .b[data-tab])", ".a.a", ".b[data-tab]"); // :is() weighs as its heaviest
  same("html.light :is(.w-1\\.5, .b)", "html.light .w-1\\.5", "html.light .b");
});

test("one that can't be said another way with the same meaning and weight is left", () => {
  for (const s of [".a", ".a:is(.b, .c)", ".a :is(.b .c, .d)", ":is(.a, #b)", ".x :is(p, .a)", ":is(.a, :popover-open)", ":is(.a:not(.b), .c)", ".x [data-on]:is(p, ul)", ":where(.a) :where(*:not(.b *))", ".x > :not(:last-child)"])
    assert.deepEqual(bucketed(s), [s], s);
});

test("what is changed in Trellis's style sheet is still there", () => {
  const css = readFileSync(new URL("../node_modules/@danfessler/trellis/dist/style.css", import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const rule = (re) => css.split("}").map((r) => r.split("{")).filter(([sel]) => re.test(sel.trim()));
  assert.deepEqual(rule(TRELLIS_RESET).map(([, body]) => body.trim()), ["box-sizing: border-box;"]);
  const [[word]] = rule(/snap-preview"\] span/);
  assert.equal(outlineWord(word).match(/"\] > span/g)?.length, 2);
  // Each is an element with its word right inside it.
  const js = readFileSync(new URL("../node_modules/@danfessler/trellis/dist/index.js", import.meta.url), "utf8").replace(/\s+/g, " ");
  assert.match(js, /"data-trellis-part": "snap-preview", "aria-hidden": "true" \}, h\("span"/);
  assert.match(js, /"data-trellis-part": "marquee-target", "aria-hidden": "true" \}, h\("span"/);
});
