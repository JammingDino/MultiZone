// A narrow chat pane (~200 px): every card under a turn goes through one row that stacks by the pane's own width.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const src = readFileSync(new URL("../src/components/Chat/TurnErrorNotice.tsx", import.meta.url), "utf8");

test("the turn's cards stack in a narrow pane", () => {
  assert.equal(src.match(/<Tile /g).length, 1, "a card lays out its own icon row instead of CardRow");
  assert.equal(src.match(/<CardRow /g).length, 6);
  assert.match(src, /className="@container flex flex-col gap-2"/);
  assert.match(src, /order-last min-w-0 basis-full [^"]*@\[17rem\]:flex-1/);
});
