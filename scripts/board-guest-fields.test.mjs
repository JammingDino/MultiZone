// What of a drawing a guest may see is a list of fields (src-tauri/src/remote/share.rs FIELDS); any other stays the owner's.
// A field added to a drawing in src/lib/types.ts is seen by guests only once it is put there, or named private here.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (f) => readFileSync(new URL(`../${f}`, import.meta.url), "utf8");
const PRIVATE = ["pdf", "from", "fill", "had", "ask"];

test("every field of a drawing is one guests see or one named private", () => {
  const ts = read("src/lib/types.ts"), from = ts.indexOf("export interface BoardStroke"), to = ts.indexOf("export interface BoardChat ");
  const all = ts.slice(ts.indexOf("export type BoardItem = "), ts.indexOf("\n", ts.indexOf("export type BoardItem = ")));
  const text = (ts.slice(from, to) + all.slice(all.indexOf("& {"))).replace(/\/\*\*.*?\*\//gs, "").replace(/\bfill\?: \{[^}]*\}/, "fill?: object");
  const fields = new Set([...text.matchAll(/(?:^|[{;])\s*([a-z][a-z0-9]*)\??:/gm)].map((m) => m[1]));
  const shown = new Set([...read("src-tauri/src/remote/share.rs").match(/const FIELDS: &\[&str\] = &\[(.*?)\];/s)[1].matchAll(/"(\w+)"/g)].map((m) => m[1]));
  assert.ok(fields.size > 60, `${fields.size} fields read`);
  assert.deepEqual([...fields].filter((f) => !shown.has(f)).sort(), [...PRIVATE].sort());
  assert.deepEqual([...shown].filter((f) => !fields.has(f)), []);
});
