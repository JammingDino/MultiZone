// A click on a link never loads a page in the app's place (src/lib/linkClicks.ts).
import test from "node:test";
import assert from "node:assert/strict";
import { linkKind } from "../src/lib/linkClicks.ts";

test("web links go to the browser, footnotes stay on the page, the rest goes nowhere", () => {
  for (const u of ["https://a.test/x", "HTTP://a.test", "mailto:a@b.test"]) assert.equal(linkKind(u), "web", u);
  assert.equal(linkKind("#user-content-fn-1"), "here");
  for (const u of ["", "#", "docs/readme.md", "/settings", "file:///etc/hosts", "javascript:void 0"]) assert.equal(linkKind(u), "nowhere", u);
  assert.equal(linkKind("blob:http://a/1"), "own");
});
