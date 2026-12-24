// Every "Settings → Tab → Section" the app, its help and the README say must name a real tab, and a real heading or control in it.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";

const generated = readFileSync("src/lib/settingsIndex.generated.ts", "utf8");
const index = JSON.parse(generated.slice(generated.indexOf("= [") + 2, generated.lastIndexOf("]") + 1));
const tabs = new Map([["Zones", ["New zone", "Library"]]]); // its page is the zone library, which the index does not read
for (const e of index) tabs.set(e.tabLabel, [...(tabs.get(e.tabLabel) ?? []), e.heading, ...e.keywords]);

const files = ["README.md", ...["src", "src-tauri/src"].flatMap((root) =>
  readdirSync(root, { recursive: true }).filter((f) => /\.(tsx?|rs|md)$/.test(f) && !f.includes("generated")).map((f) => `${root}/${f}`))];
const ARROW = /^ ?(?:→|›|>|&gt;) /;

test("every Settings → … in the words people read exists", () => {
  const bad = [];
  let seen = 0;
  for (const file of files) {
    // Comments go; lines join, so a path that wraps is still read.
    const text = readFileSync(file, "utf8").split("\n").map((l) => l.trim()).filter((l) => !/^(\/\/|\/\*|\*(?!\*)|\{\/\*)/.test(l)).join(" ");
    for (const m of text.matchAll(/Settings(?= ?(?:→|›|>|&gt;) [A-Z])/g)) {
      let rest = text.slice(m.index + m[0].length).replace(ARROW, "").replace(/&amp;/g, "&").replace(/\*\*/g, "");
      seen++;
      const tab = [...tabs.keys()].find((t) => rest.startsWith(t));
      if (!tab) { bad.push(`${file}: Settings → ${rest.slice(0, 40)}`); continue; }
      rest = rest.slice(tab.length);
      if (!ARROW.test(rest)) continue;
      rest = rest.replace(ARROW, "");
      if (!/^[A-Z]/.test(rest)) continue; // "(a provider)"
      const first = rest.match(/^\w+/)[0]; // "Google first": a heading may be longer than what is said
      if (!tabs.get(tab).some((h) => h && (rest.startsWith(h) || h.startsWith(first + " ")))) bad.push(`${file}: Settings → ${tab} → ${rest.slice(0, 40)}`);
    }
  }
  assert.ok(seen > 100, `only ${seen} read`);
  assert.deepEqual(bad, []);
});
