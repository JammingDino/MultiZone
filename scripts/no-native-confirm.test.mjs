import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";

test("nothing asks with window.confirm, which the app window answers yes to unasked (T285)", () => {
  const src = new URL("../src/", import.meta.url);
  const asking = readdirSync(src, { recursive: true })
    .filter((f) => /\.tsx?$/.test(f))
    .filter((f) => readFileSync(new URL(f.replaceAll("\\", "/"), src), "utf8").split("\n")
      .some((line) => /window\.confirm\(/.test(line.split("//")[0])));
  assert.deepEqual(asking, []);
});
