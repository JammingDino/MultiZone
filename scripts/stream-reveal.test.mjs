// Streamed text pacing and the reveal spans (0.18.3).

import test from "node:test";
import assert from "node:assert/strict";
import { step, rehypeReveal } from "../src/lib/streamReveal.ts";

test("off shows everything that has arrived", () => {
  assert.deepEqual(step("hello world", 0, 0, 16, 0, "char"), { pos: 11, end: 11 });
});

test("a burst is spread out: a backlog drains over about the smoothing window", () => {
  const src = "x".repeat(300);
  let pos = 0, shown = 0, ticks = 0;
  const first = step(src, pos, shown, 33, 300, "char");
  assert.ok(first.end > 0 && first.end < 60, `first tick shows a slice, not the burst (${first.end})`);
  while (shown < src.length && ticks < 1000) {
    ({ pos, end: shown } = step(src, pos, shown, 33, 300, "char"));
    ticks++;
  }
  assert.equal(shown, 300);
  assert.ok(ticks > 10, `took ${ticks} ticks`);
});

test("by word, a word still arriving is held back until it is whole", () => {
  const src = "alpha beta gamma";
  const r = step(src, 0, 0, 180, 300, "word");
  assert.ok(r.end === 0 || /\s/.test(src[r.end - 1]), `ends at a word boundary (${r.end})`);
  // The end of the text is always reached, whatever the unit.
  assert.equal(step(src, 15.9, 11, 1000, 300, "word").end, src.length);
});

test("the reveal never goes backwards", () => {
  assert.equal(step("abc def", 3, 5, 1, 300, "word").end, 5);
});

test("spans wrap words and characters, and leave code and whitespace alone", () => {
  const tree = { type: "root", children: [
    { type: "element", tagName: "p", children: [{ type: "text", value: "hi you" }] },
    { type: "element", tagName: "pre", children: [{ type: "text", value: "code here" }] },
  ] };
  rehypeReveal({ unit: "char" })(tree);
  const p = tree.children[0].children[0].children;
  assert.equal(tree.children[0].children[0].tagName, "mz-run");
  assert.equal(p.length, 3);
  assert.deepEqual(p[1], { type: "text", value: " " });
  assert.equal(p[0].children.length, 2);
  assert.deepEqual(p[0].children[0].properties.className, ["mz-tok"]);
  assert.deepEqual(tree.children[1].children, [{ type: "text", value: "code here" }]);

  const words = { type: "root", children: [{ type: "element", tagName: "p", children: [{ type: "text", value: "hi you" }] }] };
  rehypeReveal({ unit: "word" })(words);
  assert.deepEqual(words.children[0].children[0].children[0].properties.className, ["mz-w", "mz-tok"]);
});

test("by character, an emoji sequence stays one span", () => {
  const tree = { type: "root", children: [{ type: "element", tagName: "p", children: [{ type: "text", value: "a👍🏽👨‍👩‍👧🇳🇿" }] }] };
  rehypeReveal({ unit: "char" })(tree);
  const chars = tree.children[0].children[0].children[0].children.map((s) => s.children[0].value);
  assert.deepEqual(chars, ["a", "👍🏽", "👨‍👩‍👧", "🇳🇿"]);
  // An emoji's colour glyph ignores `color`, so it is marked to fade by opacity; a letter is not.
  const classes = tree.children[0].children[0].children[0].children.map((s) => s.properties.className.join(" "));
  assert.deepEqual(classes, ["mz-tok", "mz-tok mz-emo", "mz-tok mz-emo", "mz-tok mz-emo"]);
});

test("a long paragraph keeps spans only in its last two runs, and earlier runs keep their place", () => {
  const text = (n) => Array.from({ length: n }, (_, i) => `w${i}`).join(" ");
  const runsOf = (n) => {
    const tree = { type: "root", children: [{ type: "element", tagName: "p", children: [{ type: "text", value: text(n) }] }] };
    rehypeReveal({ unit: "char" })(tree);
    return tree.children[0].children;
  };
  const r = runsOf(32 * 5 + 3);
  assert.equal(r.length, 6);
  assert.ok(r.every((x) => x.tagName === "mz-run"));
  assert.deepEqual(r.slice(0, 4).map((x) => x.children.length), [1, 1, 1, 1], "settled runs are one text node");
  assert.equal(r[0].children[0].value, text(32) + " ");
  assert.equal(r[4].children[0].tagName, "span");
  // The visible text is unchanged by the split.
  const flat = (n) => n.type === "text" ? n.value : (n.children ?? []).map(flat).join("");
  assert.equal(r.map(flat).join(""), text(32 * 5 + 3));
  // One more word doesn't move a run boundary: run 4's spans keep their keys.
  assert.equal(runsOf(32 * 5 + 4)[4].children.length, r[4].children.length);
});

test("the pacing never stops inside an emoji sequence, by character or adaptive", () => {
  const src = "hi 👨‍👩‍👧 and 🇳🇿 👍🏽 done";
  const cuts = new Set(Array.from(new Intl.Segmenter().segment(src), (g) => g.index).concat(src.length));
  for (const unit of ["char", "adaptive"]) {
    let pos = 0, shown = 0;
    while (shown < src.length) {
      ({ pos, end: shown } = step(src, pos, shown, 16, 3000, unit));
      assert.ok(cuts.has(shown), `${unit}: stopped mid-emoji at ${shown} (${JSON.stringify(src.slice(0, shown))})`);
    }
  }
});

test("adaptive: a word that lands whole is one span, one seen half written keeps its letters, and neither changes after", () => {
  const seen = new Map();
  const draw = (source) => {
    const tree = { type: "root", children: [{ type: "element", tagName: "p", children: [{ type: "text", value: source.trimEnd() }] }] };
    rehypeReveal({ unit: "adaptive", seen, whole: /\s$/.test(source) })(tree);
    return tree.children[0].children.flatMap((run) => run.children).filter((n) => n.tagName).map((n) => n.children[0].tagName ? "letters" : "one").join(" ");
  };
  assert.equal(draw("alpha beta "), "one one");
  assert.equal(draw("alpha beta"), "one one", "trimmed as its part ends, the last word is still the one it was");
  assert.equal(draw("alpha beta gam"), "one one letters");
  assert.equal(draw("alpha beta gamma delta "), "one one letters one");
  // Bold at the very end is still the end.
  const bold = { type: "root", children: [{ type: "element", tagName: "p", children: [{ type: "text", value: "so " }, { type: "element", tagName: "strong", children: [{ type: "text", value: "bo" }] }] }, { type: "text", value: "\n" }] };
  rehypeReveal({ unit: "adaptive", seen: new Map(), whole: false })(bold);
  assert.equal(bold.children[0].children[1].children[0].children[0].children[0].tagName, "span");
});
