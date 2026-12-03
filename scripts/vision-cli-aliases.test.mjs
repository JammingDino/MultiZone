// The zone editor's Images Yes/No on Auto shows the backend's answer (4 Dec sweep 6):
// a Claude Code zone's "sonnet" takes images in ocr.rs, so the page must say Yes too.
import test from "node:test";
import assert from "node:assert/strict";
import { isVisionCapable } from "../src/lib/vision.ts";

test("Claude Code's model aliases take images, as the backend decides", () => {
  for (const m of ["sonnet", "opus", "haiku", "fable", "Sonnet"]) assert.equal(isVisionCapable(m), true, m);
});

test("only as whole names", () => {
  for (const m of ["magnum-opus-7b", "sonnet-poet-13b"]) assert.equal(isVisionCapable(m), false, m);
});
