// Reset says what it leaves behind, as docs/PRIVACY.md does (T480). Words only: what it deletes is reset_database's.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const tab = readFileSync(new URL("../src/components/Settings/tabs/DataTab.tsx", import.meta.url), "utf8");

test("the Reset warning names what stays", () => {
  assert.doesNotMatch(tab, /Deletes everything|Yes, delete everything/);
  for (const kept of ["meeting recordings", "copies of files", "cookies and history", "dictation and OCR models", "zone library", "drafts", "logs", "Keychain"]) assert.ok(tab.includes(kept), kept);
});
