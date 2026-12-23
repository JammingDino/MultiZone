// The Grid's cards take their colours from the theme (src/lib/gridTheme.ts): every theme, every state, still reads.
import test from "node:test";
import assert from "node:assert/strict";
import { contrast } from "../src/lib/color.ts";
import { GRID_LOOKS, chipOn, gridTone, hueOf, lookColours, lookCss, lookOf, mix, paletteOf, toneCss, wearTheme } from "../src/lib/gridTheme.ts";
import { THEME_PRESETS, presetPalette, presetPrefs } from "../src/lib/themes.ts";

const STATES = ["needs", "working", "done", "idle", "finished", "failed", "gone", "locked", "private"];

test("mix goes from one colour to the other", () => {
  assert.equal(mix("#000000", "#ffffff", 0), "#000000");
  assert.equal(mix("#000000", "#ffffff", 1), "#ffffff");
  assert.equal(mix("#000000", "#ffffff", 0.5), "#808080");
});

test("in every built-in theme, a card's title and state word read on its fill (4.5:1)", () => {
  for (const preset of THEME_PRESETS) {
    const prefs = presetPrefs(preset), p = { ...presetPalette(preset), mode: prefs.mode, accent: prefs.accent };
    for (const s of STATES) {
      const t = gridTone(s, p);
      assert.ok(contrast(t.text, t.fill) >= 4.5, `${preset.name} ${s}: title ${t.text} on ${t.fill} is ${contrast(t.text, t.fill).toFixed(2)}`);
      assert.ok(contrast(t.word, t.fill) >= 4.5, `${preset.name} ${s}: word ${t.word} on ${t.fill} is ${contrast(t.word, t.fill).toFixed(2)}`);
    }
  }
});

const palOf = (pr) => { const prefs = presetPrefs(pr); return { ...presetPalette(pr), mode: prefs.mode, accent: prefs.accent }; };
test("a card follows the theme: Lagoon's working card is teal, Grove's green", () => {
  assert.equal(gridTone("working", palOf(THEME_PRESETS.find((x) => x.id === "lagoon"))).edge, "#2bbfc4");
  assert.equal(gridTone("working", palOf(THEME_PRESETS.find((x) => x.id === "grove"))).edge, "#5fbf7f");
});

test("in every theme a card that needs you never looks like a working one", () => {
  for (const pr of THEME_PRESETS) {
    const p = palOf(pr), needs = gridTone("needs", p), work = gridTone("working", p);
    // a different hue, or the working one has gone quiet (no ring, a thinner edge) beside the ringed amber
    assert.ok(hueGap(hueOf(needs.edge), hueOf(work.edge)) >= 40 || (work.glow === null && needs.glow !== null), `${pr.name}: needs ${needs.edge} vs working ${work.edge}`);
  }
});
const hueGap = (a, b) => (a < 0 || b < 0 ? 180 : Math.min(Math.abs(a - b), 360 - Math.abs(a - b)));

test("the theme in force gives the palette, and every state its colours in the style sheet", () => {
  for (const pr of THEME_PRESETS) assert.deepEqual(paletteOf(presetPrefs(pr)), palOf(pr), pr.name);
  assert.equal(paletteOf({ mode: "dark", accent: "#123456", colorsDark: { panel: "not a colour" } }).panel, paletteOf({ mode: "dark", accent: "#123456" }).panel, "a value that is no colour never reaches the style sheet");
  const p = palOf(THEME_PRESETS.find((x) => x.id === "lagoon")), css = toneCss(p);
  for (const s of STATES) assert.ok(css.includes(`[data-tone="${s}"]{--gc-fill:${gridTone(s, p).fill};`), s);
});

test("the phone's lists get the cards' working and failed colours as page variables", () => {
  for (const preset of THEME_PRESETS) {
    const prefs = presetPrefs(preset), p = { ...presetPalette(preset), mode: prefs.mode, accent: prefs.accent };
    const css = toneCss(p);
    assert.ok(css.includes(`--mz-working:${gridTone("working", p).edge};`), `${preset.name}: working`);
    assert.ok(css.includes(`--mz-failed:${gridTone("failed", p).edge};`), `${preset.name}: failed`);
  }
});

test("in every theme and look, a card's words and every state's word and chip read on what is behind them (4.5:1)", () => {
  for (const pr of THEME_PRESETS) for (const [look] of GRID_LOOKS) {
    const p = palOf(pr), c = lookColours(look, p), dark = p.mode === "dark", at = `${pr.name} ${look}`;
    const reads = (what, a, b) => assert.ok(contrast(a, b) >= 4.5, `${at} ${what}: ${a} on ${b} is ${contrast(a, b).toFixed(2)}`);
    reads("words", c.text, c.card); reads("quiet words", c.mute, c.card); reads("solid", c.onSolid, c.solid); reads("needs", c.onNeeds, c.needs);
    for (const s of STATES) {
      for (const g of c.under(s)) reads(s, c.word(s), g);
      reads(`${s} chip`, c.word(s), chipOn(c.word(s), c.under(s).at(-1), dark));
      if (look === "chat") reads(`quiet words in a ${s} head`, c.mute, gridTone(s, p).fill);
    }
  }
});

test("a look this app does not know is Chat, and the page gets the look's own colours", () => {
  assert.deepEqual(["glance", "colour", "neon", undefined, 3].map(lookOf), ["glance", "colour", "chat", "chat", "chat"]);
  const p = palOf(THEME_PRESETS.find((x) => x.id === "ember")), css = lookCss("colour", p);
  assert.ok(css.includes(`--gl-card:${lookColours("colour", p).card};`) && css.includes('[data-tone="needs"]:not(.mz-gc-chat)'), "chat cards keep their own");
  // Ember's own orange never fills a card: only what needs you is that loud.
  assert.notEqual(lookColours("colour", p).solid, p.accent);
});

test("the cards' colours are written once for a theme: writing them restyles the whole page (T222)", () => {
  const els = {}; let writes = 0, text = "";
  const style = { get textContent() { return text; }, set textContent(v) { writes++; text = v; } };
  globalThis.document = { getElementById: (id) => els[id] ?? null, createElement: () => style, head: { append: (e) => { els[e.id] = e; } } };
  const [a, b] = THEME_PRESETS.map(palOf);
  wearTheme(a); wearTheme(a); // the app at its start, then its first board
  assert.equal(writes, 1);
  wearTheme(b);
  assert.equal(writes, 2);
  wearTheme(b, "glance");
  assert.equal(writes, 3);
  delete globalThis.document;
});
