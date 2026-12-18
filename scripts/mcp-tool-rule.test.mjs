// Always allow a server's tools (R24): bound to the server as it was allowed.

import test from "node:test";
import assert from "node:assert/strict";
import { mcpToolRule, serverOfTool, withMcpToolRule } from "../src/lib/mcpToolRule.ts";

const gh = { id: "aaaa1111-2222", toolRule: "aaaa1111-2222@0123456789abcdef" };

test("asks by default, and an allow holds only for the server as it was", () => {
  assert.deepEqual(mcpToolRule({}, gh), { rule: "ask", changed: false });
  const r = withMcpToolRule({ shellAllow: ["git"] }, gh, "allow");
  assert.deepEqual(r.mcpAllow, [gh.toolRule]);
  assert.deepEqual(r.shellAllow, ["git"], "other rules are kept");
  assert.equal(mcpToolRule(r, gh).rule, "allow");
  const edited = { ...gh, toolRule: "aaaa1111-2222@ffffffffffffffff" };
  assert.deepEqual(mcpToolRule(r, edited), { rule: "ask", changed: true });
});

test("setting a rule replaces the old one; a deny wins", () => {
  const edited = { ...gh, toolRule: "aaaa1111-2222@ffffffffffffffff" };
  const r = withMcpToolRule(withMcpToolRule({}, gh, "allow"), edited, "allow");
  assert.deepEqual(r.mcpAllow, [edited.toolRule]);
  const d = withMcpToolRule(r, gh, "deny");
  assert.deepEqual([d.mcpAllow, d.mcpDeny], [[], [gh.id]]);
  assert.equal(mcpToolRule({ mcpAllow: [gh.toolRule], mcpDeny: [gh.id] }, gh).rule, "deny");
  assert.deepEqual(withMcpToolRule(d, gh, "ask"), { mcpAllow: [], mcpDeny: [] });
});

test("a tool name finds its server", () => {
  assert.equal(serverOfTool("mcp__aaaa1111__list_issues", [gh])?.id, gh.id);
  assert.equal(serverOfTool("mcp__bbbb1111__x", [gh]), undefined);
  assert.equal(serverOfTool("bash", [gh]), undefined);
});
