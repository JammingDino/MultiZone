// A link to a chat deleted since (a goal's lead, a run's step) says so. It opened a blank tab that never filled (T206).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const src = readFileSync(new URL("../src/store/app.ts", import.meta.url), "utf8");
const from = src.indexOf("async setActiveChat(id"), body = src.slice(from, src.indexOf("\n  },", from));

test("a chat that is not in the list is looked for once more, and no tab opens for one that is gone", () => {
  const looked = body.indexOf("get().refreshChats()"), said = body.indexOf('reportError("Couldn\'t open it")'), opens = body.indexOf("updateTabLayout");
  assert.ok(looked > 0 && looked < said && said < opens, body.slice(0, 700));
});
