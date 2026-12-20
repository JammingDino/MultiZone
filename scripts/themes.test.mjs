// Built-in themes and the numbers glass is drawn with (0.20): picking a theme
// is recognised as that theme, tweaking it is "Custom", and the default theme
// stays exactly as solid as before.

import test from "node:test";
import assert from "node:assert/strict";
import {
  THEME_PRESETS, activePreset, presetPrefs, backdropImage, surfaceVars, isTranslucent, paneTokens,
  windowAlpha, minWindowOpacity, MAC_NO_BLUR_MIN_OPACITY,
} from "../src/lib/themes.ts";

// The store's DEFAULT_THEME, as far as these functions read it.
const DEFAULTS = {
  mode: "dark", accent: "#4f9cf9", backgroundEffect: "none", shadowsEnabled: true,
  glassEnabled: false, glassStyle: "frosted", glassStrength: 0.5, backdrop: "solid",
  windowTransparent: false, windowOpacity: 0.85,
};

test("every built-in theme is recognised once applied, and only as itself", () => {
  const ids = new Set();
  for (const p of THEME_PRESETS) {
    assert.ok(!ids.has(p.id), `duplicate id ${p.id}`);
    ids.add(p.id);
    assert.equal(activePreset({ ...DEFAULTS, ...presetPrefs(p) }), p.id);
  }
});

test("a fresh install is the Default theme, whatever glass style is lying around", () => {
  assert.equal(activePreset(DEFAULTS), "default");
  assert.equal(activePreset({ ...DEFAULTS, glassStyle: "tinted", glassStrength: 0.1 }), "default");
  // The other mode's palette is not on screen, so it does not count.
  assert.equal(activePreset({ ...DEFAULTS, colorsLight: { bg: "#ffeeee" } }), "default");
  // Effects, shadows and the window are the user's own, not the theme's.
  assert.equal(activePreset({ ...DEFAULTS, backgroundEffect: "stars", shadowsEnabled: false, windowTransparent: true }), "default");
  // So is the pane gap and corner radius: layout, not palette.
  assert.equal(activePreset({ ...DEFAULTS, paneGap: 0, paneRadius: 16 }), "default");
});

test("pane gap and radius: a 2px hairline (20 Dec) and Trellis's 10px unless set, clamped to the slider range", () => {
  assert.deepEqual(paneTokens({}), { "--trellis-gap": "2px", "--trellis-radius": "10px", "--trellis-tab-radius": "7px" });
  assert.deepEqual(paneTokens({ paneGap: 0, paneRadius: 0 }), { "--trellis-gap": "0px", "--trellis-radius": "0px", "--trellis-tab-radius": "0px" });
  assert.deepEqual(paneTokens({ paneGap: 99, paneRadius: -3 }), { "--trellis-gap": "24px", "--trellis-radius": "0px", "--trellis-tab-radius": "0px" });
});

test("tweaking a theme makes it Custom", () => {
  const midnight = { ...DEFAULTS, ...presetPrefs(THEME_PRESETS.find((p) => p.id === "midnight")) };
  assert.equal(activePreset(midnight), "midnight");
  assert.equal(activePreset({ ...midnight, accent: "#ff0000" }), null);
  assert.equal(activePreset({ ...midnight, glassStrength: 0.7 }), null);
  assert.equal(activePreset({ ...midnight, backdrop: "ember" }), null);
  assert.equal(activePreset({ ...midnight, colorsDark: { ...midnight.colorsDark, text: "#ffffff" } }), null);
  assert.equal(activePreset({ ...midnight, accent: midnight.accent.toUpperCase() }), "midnight");
});

test("the default look is fully solid: no translucency, no blur, no backdrop image", () => {
  const v = surfaceVars(DEFAULTS);
  assert.equal(isTranslucent(DEFAULTS), false);
  assert.equal(v["--mz-pane-alpha"], "100%");
  assert.equal(v["--mz-window-alpha"], "1");
  assert.equal(v["--mz-blur"], "0px");
  assert.equal(v["--mz-backdrop"], "none");
  // A see-through window is only see-through when switched on.
  assert.equal(surfaceVars({ ...DEFAULTS, windowOpacity: 0.4 })["--mz-window-alpha"], "1");
});

test("glass keeps a ground under the text, and the window slider is clamped", () => {
  const strong = surfaceVars({ ...DEFAULTS, glassEnabled: true, glassStrength: 1 });
  assert.ok(parseFloat(strong["--mz-pane-alpha"]) >= 30, strong["--mz-pane-alpha"]);
  assert.ok(parseFloat(strong["--mz-float-alpha"]) >= 70, strong["--mz-float-alpha"]);
  assert.equal(surfaceVars({ ...DEFAULTS, glassEnabled: true, glassStyle: "clear" })["--mz-blur"], "0px");
  const faint = surfaceVars({ ...DEFAULTS, windowTransparent: true, windowOpacity: 0.01 });
  assert.equal(faint["--mz-window-alpha"], "0.3");
  assert.equal(isTranslucent({ ...DEFAULTS, windowTransparent: true }), true);
  assert.equal(isTranslucent({ ...DEFAULTS, windowTransparent: true, windowOpacity: 1 }), false);
});

test("backdrops: built-ins are glows, custom is a two-colour gradient", () => {
  assert.equal(backdropImage({ backdrop: "solid" }), "none");
  assert.equal(backdropImage({}), "none");
  assert.match(backdropImage({ backdrop: "dusk" }), /^radial-gradient\(/);
  assert.match(backdropImage({ backdrop: "glow" }), /var\(--color-accent\)/);
  assert.equal(
    backdropImage({ backdrop: "custom", backdropFrom: "#111111", backdropTo: "#222222", backdropAngle: 90 }),
    "linear-gradient(90deg, #111111, #222222)",
  );
  assert.match(backdropImage({ backdrop: "custom" }), /^linear-gradient\(135deg, #/);
});

// WCAG contrast of fg over bg, both "#rrggbb" or [r,g,b] 0..255.
const rgb = (h) => (Array.isArray(h) ? h : [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16)));
const lum = (c) => {
  const [r, g, b] = rgb(c).map((v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const contrast = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p); return (x + 0.05) / (y + 0.05); };
const over = (top, a, under) => rgb(top).map((v, i) => v * a + rgb(under)[i] * (1 - a));

test("macOS without blur: opacity has a floor where muted text keeps 4.5:1 over any desktop", () => {
  const t = { ...DEFAULTS, windowTransparent: true, windowOpacity: 0.3, windowBlur: "none" };
  assert.equal(minWindowOpacity(t, true), MAC_NO_BLUR_MIN_OPACITY);
  assert.equal(windowAlpha(t, true), MAC_NO_BLUR_MIN_OPACITY);
  // Blur on, or not macOS: the old 0.3 floor.
  assert.equal(windowAlpha({ ...t, windowBlur: "blur" }, true), 0.3);
  assert.equal(windowAlpha(t, false), 0.3);
  assert.equal(windowAlpha({ ...t, windowOpacity: 0.9 }, true), 0.9);
  // The page and the pane are both drawn at the window's alpha, over the worst desktop for each mode.
  const w = MAC_NO_BLUR_MIN_OPACITY;
  for (const [bg, panel, muted, desk] of [["#0b0d10", "#14171c", "#8b929e", "#ffffff"], ["#fafafa", "#ffffff", "#5b6573", "#000000"]]) {
    const pane = over(panel, w, over(bg, w, desk));
    assert.ok(contrast(muted, pane) >= 4.5, `${muted} on ${pane.map(Math.round)}: ${contrast(muted, pane).toFixed(2)}`);
  }
});
