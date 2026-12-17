import test from "node:test";
import assert from "node:assert/strict";
import { fillDefaultDirectory } from "../src/lib/fillDefaultDirectory.ts";

const run = (row) => {
  const wrote = [];
  return fillDefaultDirectory(async () => row, async (d) => wrote.push(d), async () => "/Downloads").then((r) => ({ r, wrote }));
};

test("a folder set over the API while the window loaded is kept", async () => {
  assert.deepEqual(await run('{"defaultDirectory":"/scratch"}'), { r: false, wrote: [] });
});

test("a blank or missing folder is filled", async () => {
  for (const row of [null, "{}", '{"defaultDirectory":"  "}']) assert.deepEqual(await run(row), { r: true, wrote: ["/Downloads"] });
});
