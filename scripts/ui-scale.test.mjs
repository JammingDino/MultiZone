// The size of the interface (T179): what each screen gets when nobody has chosen, and that a choice is kept.
import test from "node:test";
import assert from "node:assert/strict";
import { followsScreen, screenScale, sizesFor } from "../src/lib/uiScale.ts";

const on = (width, height, dpr) => screenScale({ width, height, dpr });

test("a big screen gets a bigger interface; a laptop, a phone and an ordinary monitor stay as they were", () => {
  assert.equal(on(1600, 1067, 1.5), 1);
  assert.equal(on(390, 844, 2), 1);
  assert.equal(on(1920, 1080, 1), 1);
  assert.equal(on(2560, 1440, 1), 1.25);
  assert.equal(on(3840, 2160, 1), 1.5);
  assert.equal(on(2160, 3840, 1), 1.5); // stood on its side
  assert.equal(on(3072, 1728, 1.25), 1.25); // 4K at 125%
  assert.equal(on(2560, 1440, 1.5), 1.125); // 4K at 150%
  assert.equal(on(3440, 1440, 1), 1.25); // wide, but no taller
  assert.equal(on(0, 0, 1), 1);
});

test("message text goes with the interface, and sizes set by hand are the sizes", () => {
  assert.deepEqual(sizesFor({ uiSizeAuto: true, uiFontSize: 20, fontSize: 12 }, 1.5), { ui: 24, message: 21 });
  assert.deepEqual(sizesFor({ uiSizeAuto: true }, 1), { ui: 16, message: 14 });
  assert.deepEqual(sizesFor({ uiSizeAuto: false, uiFontSize: 20, fontSize: 14 }, 1.5), { ui: 20, message: 14 });
  assert.deepEqual(sizesFor({ uiSizeAuto: false, fontSize: 21, fontSizeLinked: true }, 1), { ui: 24, message: 21 });
  assert.deepEqual(sizesFor({ uiSizeAuto: false, uiFontSize: 0, fontSize: 900 }, 1), { ui: 12, message: 32 });
});

test("a row from before the setting keeps a size picked by hand; the old defaults in it are not one", () => {
  assert.equal(followsScreen({}), true);
  assert.equal(followsScreen({ uiFontSize: 16, fontSize: 14, fontSizeLinked: false }), true);
  assert.equal(followsScreen({ uiFontSize: 18 }), false);
  assert.equal(followsScreen({ fontSize: 15 }), false);
  assert.equal(followsScreen({ fontSizeLinked: true }), false);
  assert.equal(followsScreen({ uiFontSize: 18, uiSizeAuto: true }), true);
  assert.equal(followsScreen({ uiFontSize: 16, uiSizeAuto: false }), false);
});
