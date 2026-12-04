// Light-theme status text (5 Dec): the override colours in styles.css hold 4.5:1
// on white and on the 10% status tints these labels sit on.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
const inks = [...css.matchAll(/html\.light :is\(\.text-(amber|green|emerald)-[^)]*\) \{ color: (#[0-9a-f]{6}); \}/g)].map((m) => [m[1], m[2]]);
const rgb = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
const lum = (c) => { const [r, g, b] = c.map((v) => { v /= 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
const ratio = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p); return (x + 0.05) / (y + 0.05); };
const tint = (h, a) => rgb(h).map((v) => v * a + 255 * (1 - a));
// Tailwind 4's amber-500, green-600, emerald-500 and yellow-600, at the 10% the app uses.
const BACKS = { white: [255, 255, 255], amber: tint("#f99c00", 0.1), green: tint("#00a544", 0.1), emerald: tint("#00bb7f", 0.1), yellow: tint("#cd8a00", 0.1) };

test("each light-theme status ink holds 4.5:1 on white and on every status tint", () => {
  assert.equal(inks.length, 3, "amber, green and emerald overrides are all there");
  for (const [family, hex] of inks) for (const [name, back] of Object.entries(BACKS))
    assert.ok(ratio(rgb(hex), back) >= 4.5, `${family} ${hex} on ${name}: ${ratio(rgb(hex), back).toFixed(2)}`);
});
