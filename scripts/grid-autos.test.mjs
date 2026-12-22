// An automation on a board (The Grid, step 8): the board's own half. Its steps, lines and places are in flow-model.test.mjs; the
// server's half (guests, joined apps, agents) is in src-tauri's remote/share.rs and api/routes.rs tests.
import test from "node:test";
import assert from "node:assert/strict";
import { pictureItems } from "../src/lib/gridCards.ts";
import { cleanItems, eraseAt, itemsText } from "../src/lib/board.ts";

test("an automation frame is kept, isn't rubbed out, and never goes out in a picture or the board's text", () => {
  const it = { t: "auto", trigger: "secret-trigger", x: 0, y: 0, w: 900, h: 440, np: { s1: [1, 2] } };
  assert.equal(cleanItems([it]).length, 1);
  assert.equal(cleanItems([{ ...it, np: [1] }]).length, 0, "np is an object of places");
  assert.equal(eraseAt([it], 450, 220, 50).length, 1);
  const pic = JSON.stringify(pictureItems([it])), text = itemsText([it]);
  assert.ok(!pic.includes("secret") && !pic.includes("auto"), pic);
  assert.ok(text.includes("automation frame") && !text.includes("secret"), text);
});
