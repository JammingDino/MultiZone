// Hold to dictate ends on letting go, not on drifting off the button (T480).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { onRelease } from "../src/lib/holdPress.ts";

const fire = (target, type, pointerId) => target.dispatchEvent(Object.assign(new Event(type), { pointerId }));
function held() {
  const target = new EventTarget(), seen = { n: 0 };
  onRelease(1, () => seen.n++, target);
  return { target, seen };
}

test("letting go anywhere, a cancel and a lost window each end it, once", () => {
  for (const type of ["pointerup", "pointercancel", "blur"]) {
    const { target, seen } = held();
    fire(target, type, 1);
    fire(target, "pointerup", 1);
    fire(target, "blur");
    assert.equal(seen.n, 1, type);
  }
});

test("another finger ends nothing", () => {
  const { target, seen } = held();
  fire(target, "pointerup", 2);
  fire(target, "pointercancel", 2);
  assert.equal(seen.n, 0);
  fire(target, "pointerup", 1);
  assert.equal(seen.n, 1);
});

test("the button no longer stops a recording when the pointer leaves it", () => {
  assert.doesNotMatch(readFileSync(new URL("../src/components/Chat/useDictation.tsx", import.meta.url), "utf8"), /onPointerLeave/);
});
