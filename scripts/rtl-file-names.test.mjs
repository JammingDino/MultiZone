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
  for (const f of ["Chat/Attachments", "Message/Message", "Workspace/FilesPanel", "Chat/Tiles"])
    assert.match(readFileSync(new URL(`../src/components/${f}.tsx`, import.meta.url), "utf8"), /isolated\([^)]*(fileName|entry\.name|lastIndexOf)/, f);
});

test("a tab's title is read the way the name starts, though a file's name is isolated left to right", async () => {
  const { isolated, titled } = await import("../src/lib/scripts.ts");
  assert.equal(titled(isolated("تقرير الحديقة.md", true)), "\u200F\u2066تقرير الحديقة.md\u2069");
  assert.equal(titled(isolated("report تقرير.md", true)), isolated("report تقرير.md", true));
  assert.equal(titled("plain.txt"), "plain.txt");
});
