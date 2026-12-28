// Accent on buttons (CR): for the default accent, every theme preset and the accent swatches,
// text on a filled button and the accent as text on the panel both hold 4.5:1 (AA).
import test from "node:test";
import assert from "node:assert/strict";
import { accentButton, accentInk, accentInkOn, contrast } from "../src/lib/color.ts";
import { THEME_PRESETS, presetPalette, presetPrefs } from "../src/lib/themes.ts";
import { markInk, paletteOf } from "../src/lib/gridTheme.ts";
import { personColour, personInk } from "../src/lib/boardLive.ts";
import { readFileSync } from "node:fs";

const swatches = [...readFileSync(new URL("../src/components/Settings/tabs/AppearanceTab.tsx", import.meta.url), "utf8")
  .match(/ACCENT_PRESETS = \[([^\]]*)\]/)[1].matchAll(/"(#[0-9a-f]{6})"/g)].map((m) => m[1]);

test("white on the default dark accent was 2.8:1; the button now reads", () => {
  assert.ok(contrast("#ffffff", "#4f9cf9") < 3);
  const b = accentButton("#4f9cf9");
  assert.equal(b.ink, "#ffffff");
  assert.ok(contrast(b.ink, b.fill) >= 4.5, String(contrast(b.ink, b.fill)));
  assert.ok(contrast(b.ink, b.hover) >= 4.5);
});

test("every preset and swatch: button text and hover, and accent text on the panel, at 4.5:1", () => {
  const accents = [...swatches.map((a) => ({ a, panel: "#14171c" })), ...swatches.map((a) => ({ a, panel: "#ffffff" }))];
  for (const p of THEME_PRESETS) {
    const pal = presetPalette(p);
    accents.push({ a: pal.accent, panel: pal.panel });
  }
  for (const { a, panel } of accents) {
    const b = accentButton(a);
    assert.ok(contrast(b.ink, b.fill) >= 4.5, `${a} button ${contrast(b.ink, b.fill).toFixed(2)}`);
    assert.ok(contrast(b.ink, b.hover) >= 4.5, `${a} hover ${contrast(b.ink, b.hover).toFixed(2)}`);
    const ink = accentInk(a, panel);
    assert.ok(contrast(ink, panel) >= 4.5, `${a} on ${panel}: ${contrast(ink, panel).toFixed(2)}`);
  }
});

test("Daylight and Paper were 3.9:1 as text on the panel; now they read, still blue-ish and dark enough only as needed", () => {
  assert.ok(contrast("#2f80ed", "#ffffff") < 4.5);
  assert.ok(contrast(accentInk("#2f80ed", "#ffffff"), "#ffffff") >= 4.5);
  assert.equal(accentInk("#4f9cf9", "#14171c"), "#4f9cf9"); // already reads: untouched
});

test("the title bar and banners sit on the page background, a shade off the panel: accent text reads there too", () => {
  // The app applies accentInk against the worst of bg, panel and panelHover (accentInkOn); Mist and Paper were 4.37 and 4.31 on bg.
  for (const p of THEME_PRESETS) {
    const pal = presetPalette(p);
    const ink = accentInkOn(pal.accent, [pal.bg, pal.panel, pal.panelHover]);
    for (const s of [pal.bg, pal.panel, pal.panelHover]) assert.ok(contrast(ink, s) >= 4.5, `${p.id} on ${s}: ${contrast(ink, s).toFixed(2)}`);
  }
});

test("a project's mark in the sidebar shows at 3:1 on a row and a hovered one, in every theme, whatever colour was picked", () => {
  const themes = THEME_PRESETS.map((t) => paletteOf(presetPrefs(t)));
  for (const p of themes) for (const c of [...swatches, "#4fb3f6", "#49c990", "#f5b94a", "#ffffff", "#ffff00", "#000000", "#14171c", "#808080"]) {
    const m = markInk(c, p);
    for (const on of [p.panel, p.panelHover]) assert.ok(contrast(m, on) >= 3, `${c} as ${m} on ${on}: ${contrast(m, on).toFixed(2)}`);
  }
  assert.equal(markInk("#f5b94a", themes[0]), "#f5b94a"); // already shows: untouched
});

test("a person's name on their colour on a shared board holds 4.5:1, whatever colour they get (T459)", () => {
  const hex = (c) => {
    const [h, s, l] = c.match(/[\d.]+/g).map(Number), a = (s / 100) * Math.min(l / 100, 1 - l / 100);
    const f = (n) => { const k = (n + h / 30) % 12; return Math.round(255 * (l / 100 - a * Math.max(-1, Math.min(k - 3, 9 - k, 1)))).toString(16).padStart(2, "0"); };
    return `#${f(0)}${f(8)}${f(4)}`;
  };
  const seen = new Set();
  for (const id of ["host", ...Array.from({ length: 200 }, (_, i) => `guest-${i}`)]) {
    const c = personColour(id), on = c.startsWith("#") ? c : hex(c);
    seen.add(c);
    assert.ok(contrast(personInk(id), on) >= 4.5, `${c} with ${personInk(id)}: ${contrast(personInk(id), on).toFixed(2)}`);
  }
  assert.equal(seen.size, 11);
});
