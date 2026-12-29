// An Arabic file name keeps its ending at the end: every place that shows one isolates it left to right.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { isolated } from "../src/lib/scripts.ts";

test("a file name in Arabic is isolated, one in English is left as it is", () => {
  assert.equal(isolated("تقرير.md", true), "\u2066تقرير.md\u2069");
  assert.equal(isolated("report.md", true), "report.md");
});

test("chips, trees and tabs use it", () => {
  for (const f of ["components/Chat/Attachments", "components/Message/Message", "components/Workspace/FilesPanel", "lib/tilesBridge"])
    assert.match(readFileSync(new URL(`../src/${f}.ts${f.startsWith("lib/") ? "" : "x"}`, import.meta.url), "utf8"), /isolated\([^)]*(fileName|entry\.name|lastIndexOf)/, f);
});

test("a tab's title is read the way the name starts, though a file's name is isolated left to right", async () => {
  const { isolated, titled } = await import("../src/lib/scripts.ts");
  assert.equal(titled(isolated("تقرير الحديقة.md", true)), "\u200F\u2066تقرير الحديقة.md\u2069");
  assert.equal(titled(isolated("report تقرير.md", true)), isolated("report تقرير.md", true));
  assert.equal(titled("plain.txt"), "plain.txt");
});

test("a row of the Files panel is cut as a tab is", () => {
  const rows = readFileSync(new URL("../src/components/Workspace/FilesPanel.tsx", import.meta.url), "utf8").match(/\S*isolated\(entry\.name, true\)/g);
  assert.equal(rows.length, 2);
  assert.ok(rows.every((r) => r.includes("titled(isolated(")), rows.join());
});

test("chips, sources, work lines and diffs cut a name as a tab does", () => {
  for (const f of ["Chat/HomeScreen", "Message/TurnChanges", "Chat/Attachments", "Chat/GrantChip", "Message/Message", "Message/CitationSources", "Message/visuals/FileVisual", "common/DiffView"]) {
    const src = readFileSync(new URL(`../src/components/${f}.tsx`, import.meta.url), "utf8");
    const bare = src.match(/(?<!titled\()isolated\((?!diff\.)[^;\n]*?, true\)/g);
    assert.equal(bare, null, `${f}: ${bare}`);
  }
});
