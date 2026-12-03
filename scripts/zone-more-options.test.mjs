// The zone editor's closed "More options" line (BM 7 follow-up): it names what
// is set inside, and a broken raw config is reported rather than thrown.

import test from "node:test";
import assert from "node:assert/strict";
import { approvalsSummary, moreOptionsSummary } from "../src/lib/zoneMoreOptions.ts";

const EMPTY = { categories: {}, shellAllow: [], shellDeny: [], editAllow: [], editDeny: [] };
const base = { fallbackName: null, ttsVoice: "", approvals: EMPTY, inputsSet: 0, toolConfig: "{}" };

test("a default zone says everything inside is default", () => {
  assert.match(moreOptionsSummary(base), /all default/);
  // keys the editor's own controls write are not "custom"
  assert.match(moreOptionsSummary({ ...base, toolConfig: '{"research":"always","agents":"auto","tts_voice":"nova"}' }), /all default/);
});

test("whatever is set is named", () => {
  const s = moreOptionsSummary({
    fallbackName: "Sweep zone", ttsVoice: " nova ", inputsSet: 2,
    approvals: { ...EMPTY, categories: { shell: true }, shellAllow: ["ls", "git status"] },
    toolConfig: '{"prompt_sections":{"memory":false},"code_exec":{"timeout_secs":10}}',
  });
  assert.equal(s, "Backup: Sweep zone · Voice: nova · Approvals: 1 override · 2 rules · 2 inputs set · Request size trimmed · Custom tool config");
});

test("a raw config mid-edit is reported, not thrown", () => {
  assert.equal(moreOptionsSummary({ ...base, toolConfig: "{bad" }), "Raw tool config isn't valid JSON");
});

test("approvals: null when the zone follows Settings", () => {
  assert.equal(approvalsSummary(EMPTY), null);
  assert.equal(approvalsSummary({ ...EMPTY, planEntry: "ask" }), "1 override");
});
