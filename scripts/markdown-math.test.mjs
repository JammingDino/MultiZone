// A formula in the app is the HTML KaTeX wrote, in one element; what KaTeX can't read is shown as rehype-katex shows it (T222).
import { test } from "node:test";
import assert from "node:assert/strict";
import katex from "katex";
import { rehypeKatexHtml, rehypeKatexLenient, stylesLater } from "../src/lib/markdownMath.ts";

const code = (tex, display) => ({ type: "element", tagName: "code", properties: { className: ["language-math", display ? "math-display" : "math-inline"] }, children: [{ type: "text", value: tex }] });
const block = (tex) => ({ type: "element", tagName: "pre", properties: {}, children: [code(tex, true)] });
const run = (plugin, ...children) => { const tree = { type: "root", children: [{ type: "element", tagName: "p", properties: {}, children }] }; plugin.call({})(tree, { message() {} }); return tree.children[0].children; };
const text = (n) => n.value ?? (n.children ?? []).map(text).join("");

test("in line and on its own line: one element with KaTeX's HTML, and the formula as its text", () => {
  const got = run(rehypeKatexHtml, { type: "text", value: "a " }, code("x^2"), block("\\frac12"));
  assert.equal(got[0].value, "a ");
  assert.deepEqual(got.slice(1).map((n) => [n.tagName, n.properties.className, text(n)]), [["mz-math", ["katex"], "x^2"], ["mz-math", ["katex-display"], "\\frac12"]]);
  assert.equal(`<span class="katex">${got[1].properties.html}</span>`, katex.renderToString("x^2"));
  assert.equal(`<span class="katex-display">${got[2].properties.html}</span>`, katex.renderToString("\\frac12", { displayMode: true }));
});

test("a \\gdef reaches the formulas after it, and only in its own text", () => {
  const [, used] = run(rehypeKatexHtml, code("\\gdef\\half{\\frac12}x"), code("\\half"));
  assert.match(used.properties.html, /mfrac/);
  assert.doesNotMatch(run(rehypeKatexHtml, code("\\half"))[0].properties.html ?? "", /mfrac/);
});

test("one that can't be read, and code that isn't maths, come out as before", () => {
  const ts = { type: "element", tagName: "code", properties: { className: ["language-ts"] }, children: [{ type: "text", value: "$x$" }] };
  for (const nodes of [() => [code("\\frac{1")], () => [ts], () => [block("\\begin{aligned} a &= b")]]) assert.deepEqual(run(rehypeKatexHtml, ...nodes()), run(rehypeKatexLenient, ...nodes()));
});

test("for a guest's page no style is left in the HTML, and words that look like one are left alone", () => {
  const html = katex.renderToString('\\frac12 \\text{ style="x"}');
  assert.match(html, / style="/);
  assert.doesNotMatch(stylesLater(html), /<[^>]* style="/);
  assert.match(stylesLater(html), /data-css="height:/);
  assert.match(stylesLater(html), /style=&quot;x/);
});
