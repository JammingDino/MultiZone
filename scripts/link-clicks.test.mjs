// A click on a link never loads a page in the app's place (src/lib/linkClicks.ts).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import * as links from "../src/lib/linkClicks.ts";

const { linkKind } = links;

test("web links go to the browser, footnotes stay on the page, the rest goes nowhere", () => {
  for (const u of ["https://a.test/x", "HTTP://a.test", "mailto:a@b.test"]) assert.equal(linkKind(u), "web", u);
  assert.equal(linkKind("#user-content-fn-1"), "here");
  for (const u of ["", "#", "docs/readme.md", "/settings", "file:///etc/hosts", "javascript:void 0"]) assert.equal(linkKind(u), "nowhere", u);
  assert.equal(linkKind("blob:http://a/1"), "own");
});

test("a dialog keeps its clicks from the page behind it, but a link in it still opens", () => {
  globalThis.window = { addEventListener() {} };
  globalThis.Element = class { closest() { return { getAttribute: (n) => (n === "href" ? "https://a.test/docs" : null), hasAttribute: () => false }; } };
  const opened = [];
  links.installLinkClicks((u) => opened.push(u));
  let stopped = false;
  links.linkClick({ defaultPrevented: false, button: 0, target: new Element(), preventDefault: () => (stopped = true) });
  assert.deepEqual([opened, stopped], [["https://a.test/docs"], true]);
  assert.match(readFileSync(new URL("../src/components/common/Modal.tsx", import.meta.url), "utf8"), /onClick=\{\(e\) => \{ linkClick\(e\.nativeEvent\); e\.stopPropagation\(\); \}\}/);
});
