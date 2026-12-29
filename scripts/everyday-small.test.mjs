// The small ones from the review of the everyday screens (T480).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (p) => readFileSync(new URL(`../src/components/${p}`, import.meta.url), "utf8");

test("locks, Archived, tags, the knowledge wait and the This chat toggles", () => {
  assert.match(read("Settings/tabs/DataTab.tsx"), /Passwords don't match\./);
  const everything = read("Everything/EverythingView.tsx");
  assert.match(everything, /archived\.length > 200/);
  assert.match(everything, /useMemo\(\(\) => goneChats\(/);
  const projects = read("Projects/ProjectsPanel.tsx");
  assert.match(projects, /onSaveTag\(t: Tag\) \{ await onSaved\(\); setSelectedId\(t\.id\); setIsNew\(false\); \}/);
  assert.match(projects, /while \(open\.current && await reload\(\)\)/);
  for (const call of read("Workspace/ChatSection.tsx").match(/void (setChatProject|toggle\w+|removeChatTag|addChatTag)\([^;}]*/g)) assert.match(call, /\.catch\(/, call);
});
