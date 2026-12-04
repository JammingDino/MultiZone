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

// 5 Dec: violet and indigo filled buttons read at 4.2-4.5:1, and zone names on the panels
// at 4.2-4.4:1. Every built-in zone colour now reaches 4.5:1 both ways, in both themes.
import { contrast, fillFor, inkMix } from "../src/lib/color.ts";
const ZONES = ["#3b82f6", "#f97316", "#f43f5e", "#ef4444", "#ec4899", "#eab308", "#8b5cf6", "#84cc16", "#6366f1", "#22c55e", "#14b8a6", "#06b6d4", "#4f9cf9", "#000080", "#ffff00"];
const mix = (a, t, p) => "#" + [1, 3, 5].map((i) => Math.round((parseInt(a.slice(i, i + 2), 16) * p + parseInt(t.slice(i, i + 2), 16) * (100 - p)) / 100).toString(16).padStart(2, "0")).join("");

test("a filled zone button's label reads at 4.5:1, and a colour that already does is left alone", () => {
  for (const z of ZONES) assert.ok(contrast(fillFor(z), inkOn(fillFor(z))) >= 4.5, z);
  assert.equal(fillFor("#1d4ed8"), "#1d4ed8");
  assert.equal(fillFor("#f59e0b"), "#f59e0b");
  assert.equal(fillFor("var(--color-accent)"), "var(--color-accent)");
});

test("a zone's name reads at 4.5:1 on both panels, and keeps as much of its colour as it can", () => {
  for (const z of ZONES) {
    assert.ok(contrast(mix(z, "#e4e6eb", inkMix(z, "#14171c", "#e4e6eb", 100)), "#14171c") >= 4.5, "dark " + z);
    assert.ok(contrast(mix(z, "#1f2329", inkMix(z, "#fafafa", "#1f2329", 60)), "#fafafa") >= 4.5, "light " + z);
  }
  assert.equal(inkMix("#f97316", "#14171c", "#e4e6eb", 100), 100);
  assert.ok(inkMix("#6366f1", "#14171c", "#e4e6eb", 100) < 100);
});
