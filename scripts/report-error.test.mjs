// reportError makes the handler: handed over as it is, it takes the error for its words and shows nothing (T253).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";

const src = new URL("../src/", import.meta.url);

test("every failure handed to reportError says what failed", () => {
  const bare = readdirSync(src, { recursive: true }).filter((f) => /\.tsx?$/.test(f))
    .flatMap((f) => [...readFileSync(new URL(f.replaceAll("\\", "/"), src), "utf8").matchAll(/(?:catch\(|, )reportError\)/g)].map((m) => `${f}: ${m[0]}`));
  assert.deepEqual(bare, []);
});
