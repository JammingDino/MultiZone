// A label on a zone's own colour stays readable (4 Dec bug sweep): white where it
// holds 3:1, near-black on amber, green and light accents.
import test from "node:test";
import assert from "node:assert/strict";
import { inkOn } from "../src/lib/color.ts";

test("white on dark and saturated colours, near-black on light ones", () => {
  for (const bg of ["#8b5cf6", "#6366f1", "#ef4444", "#2f80ed", "#111111"]) assert.equal(inkOn(bg), "#ffffff", bg);
  for (const bg of ["#f59e0b", "#22c55e", "#4f9cf9", "#ffffff", "#fd0"]) assert.equal(inkOn(bg), "#111111", bg);
});

test("a CSS variable keeps white, as before", () => {
  assert.equal(inkOn("var(--color-accent)"), "#ffffff");
});
