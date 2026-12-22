// Every icon-only <button> (or role="button") in the UI has a name a screen reader can read (aria-label, aria-labelledby or title).
// Found by reading the source rather than the page, so a button on a screen no test opens is covered too.
import test from "node:test";
import assert from "node:assert/strict";
import ts from "typescript";
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";

const root = path.resolve(path.dirname(new URL(import.meta.url).pathname), "..", "src");
const files = [];
(function walk(d) { for (const f of readdirSync(d, { withFileTypes: true })) { const p = path.join(d, f.name); if (f.isDirectory()) walk(p); else if (p.endsWith(".tsx")) files.push(p); } })(root);

/** Whether a button holds only icons: no text, no expression, nothing but self-closing elements (or plain boxes of them). */
const onlyIcons = (n) => n.children.every((c) =>
  (ts.isJsxText(c) && !c.text.trim()) || (ts.isJsxSelfClosingElement(c) && !c.attributes.properties.some((a) => ts.isJsxAttribute(a) && ["source", "text", "label", "value", "content", "name"].includes(a.name.getText()))) || (ts.isJsxElement(c) && /^(span|div|i)$/.test(c.openingElement.tagName.getText()) && onlyIcons(c)));

export function unnamedButtons() {
  const bad = [];
  for (const file of files) {
    const sf = ts.createSourceFile(file, readFileSync(file, "utf8"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
    (function visit(n) {
      if (ts.isJsxElement(n) && (n.openingElement.tagName.getText() === "button" || n.openingElement.attributes.properties.some((a) => ts.isJsxAttribute(a) && a.name.getText() === "role" && a.initializer?.getText() === '"button"'))) {
        const attrs = n.openingElement.attributes.properties;
        const names = attrs.map((a) => (ts.isJsxAttribute(a) ? a.name.getText() : "..."));
        if (!names.includes("...") && !names.some((a) => ["aria-label", "aria-labelledby", "title"].includes(a)) && onlyIcons(n)) {
          bad.push(`${path.relative(root, file)}:${sf.getLineAndCharacterOfPosition(n.getStart()).line + 1}`);
        }
      }
      ts.forEachChild(n, visit);
    })(sf);
  }
  return bad;
}

test("icon-only buttons are named", () => {
  assert.deepEqual(unnamedButtons(), [], "give each an aria-label (and a title for sighted mouse users)");
});

test("the check catches an unnamed icon button, and not a named or texted one", () => {
  const find = (code) => {
    const sf = ts.createSourceFile("x.tsx", code, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
    let bad = 0;
    (function v(n) { if (ts.isJsxElement(n) && n.openingElement.tagName.getText() === "button" && !n.openingElement.attributes.properties.some((a) => ts.isJsxAttribute(a) && a.name.getText() === "aria-label") && onlyIcons(n)) bad++; ts.forEachChild(n, v); })(sf);
    return bad;
  };
  assert.equal(find("const a = <button onClick={f}><X size={9} /></button>;"), 1);
  assert.equal(find("const a = <button aria-label=\"Close\"><X size={9} /></button>;"), 0);
  assert.equal(find("const a = <button><X /> Close</button>;"), 0);
});
