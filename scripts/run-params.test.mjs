// Saved runs (sweep 15 call): every {{blank}} is a parameter, declared ones kept first.
import test from "node:test";
import assert from "node:assert/strict";
import { runParams } from "../src/lib/types.ts";

const run = (template, params) => ({ template, paramsJson: JSON.stringify(params) });

test("undeclared blanks are added as required, in template order", () => {
  assert.deepEqual(
    runParams(run("Notes for {{version}} in a {{ tone }} tone, {{version}} again", [{ name: "tone", default: "brief" }])),
    [{ name: "tone", default: "brief" }, { name: "version", required: true }],
  );
});

test("an unreadable list still asks for the blanks", () => {
  assert.deepEqual(runParams({ template: "{{a}}", paramsJson: "not json" }), [{ name: "a", required: true }]);
  assert.deepEqual(runParams(run("no blanks", [])), []);
});
