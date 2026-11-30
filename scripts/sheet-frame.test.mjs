// HTML/SVG cheat sheets (src/lib/sheetFrame.ts): the fence study.rs stores
// them in is found again, and the frame document keeps the sheet locked in.

import test from "node:test";
import assert from "node:assert/strict";
import { sheetFrame, frameDoc, SHEET_CSP } from "../src/lib/sheetFrame.ts";

test("a body that is one html or svg fence is a framed sheet", () => {
  assert.deepEqual(sheetFrame("```html\n<b>V = IR</b>\n```"), { format: "html", source: "<b>V = IR</b>" });
  assert.deepEqual(sheetFrame("\n````svg\n<svg/>\n```\n````\n"), { format: "svg", source: "<svg/>\n```" });
});

test("Markdown, other fences and a fence with Markdown around it stay Markdown", () => {
  assert.equal(sheetFrame("## Ohm\n$V = IR$"), null);
  assert.equal(sheetFrame("```js\nx\n```"), null);
  assert.equal(sheetFrame("```html\n<b>a</b>\n```\n\nmore notes"), null);
  // Two blocks with Markdown between them, not one fence.
  assert.equal(sheetFrame("```html\n<b>a</b>\n```\n## Notes\n```html\n<i>b</i>\n```"), null);
});

test("the frame document puts the CSP first and strips meta tags", () => {
  const doc = frameDoc('<meta http-equiv="refresh" content="0;url=https://x"><me<meta>ta http-equiv=refresh><p>hi</p>', {
    bg: "rgb(20, 20, 20)",
    text: "#eee",
  });
  assert.ok(doc.startsWith(`<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${SHEET_CSP}">`));
  assert.equal(doc.match(/<meta/gi).length, 2, "only the frame's own");
  assert.match(SHEET_CSP, /default-src 'none'/);
  assert.ok(!/script-src|connect-src|https?:/.test(SHEET_CSP), "nothing loosened");
  assert.ok(doc.includes("background:rgb(20, 20, 20)") && doc.endsWith("<p>hi</p></body></html>"));
});

test("a theme colour cannot close the style block", () => {
  const doc = frameDoc("x", { bg: "red}</style><script>alert(1)</script>", text: "" });
  assert.ok(!doc.includes("<script>"));
  assert.ok(doc.includes("color:#111"), "an empty colour falls back");
});
