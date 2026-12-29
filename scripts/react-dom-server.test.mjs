// The app's build leaves react-dom's streaming renderer out; a React where that no longer works must fail it (T482).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { legacyServerOnly } from "../scripts/react-dom-server.ts";

const real = readFileSync(new URL("../node_modules/react-dom/server.browser.js", import.meta.url), "utf8");
const on = { error: (m) => { throw new Error(m); } }, id = "/x/node_modules/react-dom/server.browser.js";

test("the React we have: only the renderer for static markup is loaded", () => {
  const p = legacyServerOnly();
  const { code } = p.transform.call(on, real, id);
  assert.match(code, /l = require\('\.\/cjs\/react-dom-server-legacy\.browser\.production\.js'\)/);
  assert.doesNotMatch(code, /react-dom-server\.browser/);
  p.generateBundle.call(on);
});

test("a React that writes the file another way fails the build, and so does one without the file", () => {
  for (const other of [real.replaceAll("s = require", "t = require"), real.replaceAll("s = require('./cjs/", "s = require('./esm/"), real.replaceAll("s = require(", "s=require("), "module.exports = {}"]) {
    assert.throws(() => legacyServerOnly().transform.call(on, other, id), /could not be left out/);
  }
  assert.throws(() => legacyServerOnly().generateBundle.call(on), /was not in the build/);
  for (const other of ["/x/other.js", `${id}?commonjs-es-import`]) assert.equal(legacyServerOnly().transform.call(on, "s = 1", other), undefined);
});
