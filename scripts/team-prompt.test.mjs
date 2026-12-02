// 0.23.3: file claims are gone; the edit tools coordinate agents. No prompt
// the app ships may still tell a model to claim or release files.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const files = ["src/lib/defaultZones.ts", "src/lib/defaultSkills.ts", "src/lib/types.ts", "src-tauri/src/commands/messages/context.rs"];

test("no shipped prompt mentions claiming or releasing files", () => {
  for (const f of files) {
    const text = readFileSync(new URL(`../${f}`, import.meta.url), "utf8");
    for (const word of ["claim_files", "release_files", "Claim before you write", "has claimed", "who holds"]) {
      assert.ok(!text.includes(word), `${f} still says "${word}"`);
    }
  }
});
