// What a board's press sets to what it already is draws nothing again (src/lib/useSame.ts, T217).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createElement, useState } from "react";
import { renderToString } from "react-dom/server";
import { useSame } from "../src/lib/useSame.ts";

/** A component that sets the same value at every draw, as a board does at every press; how often it was drawn, and what it said. */
const draws = (use, to) => { let n = 0; const html = renderToString(createElement(function Board() { const [v, set] = use(0); n++; for (const x of to) set(x); return `${v}`; })); return [n, html]; };

test("a value that is new is drawn once, the same one never again", () => {
  assert.deepEqual(draws(useSame, [0]), [1, "0"]);
  assert.deepEqual(draws(useSame, [3]), [2, "3"]);
  assert.deepEqual(draws(useSame, [3, 3, 3]), [2, "3"]);
  assert.throws(() => draws(useState, [0]), /re-renders/); // plain state draws again for what it already is
});

test("the size of a board's buttons stops at the cards, so growing them for a finger leaves every card's words alone", () => {
  const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
  assert.match(css.match(/^\.mz-gc-host \{[^}]*\}/m)[0], /--cell: initial;/);
});
