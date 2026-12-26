import test from "node:test";
import assert from "node:assert/strict";
import { footClear } from "../src/lib/footClear.ts";

test("a phone's Undo sits at the foot, over whatever is fixed there", () => {
  assert.equal(footClear(844, 50, []), 836);
  assert.equal(footClear(844, 50, [{ top: 730, bottom: 844 }]), 722, "above the message box");
  assert.equal(footClear(844, 50, [{ top: 660, bottom: 720 }, { top: 730, bottom: 844 }]), 652, "and above the approval just over it");
  assert.equal(footClear(844, 50, [{ top: 200, bottom: 400 }]), 836, "a box in the middle of the page is not in the way");
});

test("with no room above what is in the way it stays in sight, at the top", () => {
  assert.equal(footClear(844, 50, [{ top: 40, bottom: 840 }]), 58);
});
