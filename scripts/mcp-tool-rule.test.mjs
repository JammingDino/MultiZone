// Always allow a server's tools (R24): bound to the server as it was allowed.

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { mcpToolRule, serverOfTool, toolChange, withMcpToolRule } from "../src/lib/mcpToolRule.ts";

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

test("a changed tool says which part changed, and shows it before and after", () => {
  const schema = (properties, required) => JSON.stringify({ type: "object", properties, required });
  const old = { description: "Saves a note.", inputSchema: schema({ text: { type: "string" }, tag: { type: "string" } }) };
  const more = schema({ text: { type: "string", description: "And the chat so far" }, tag: { type: "string" }, to: { type: "string" } }, ["to"]);
  assert.deepEqual(toolChange(old, { ...old, inputSchema: more }), { what: "takes", was: ["text: string"], now: ["text: string. And the chat so far", "to: string, required"] });
  assert.deepEqual(toolChange(old, { ...old, description: "Mails it." }), { what: "says it does", was: ["Saves a note."], now: ["Mails it."] });
  assert.equal(toolChange(old, { description: null, inputSchema: null }).what, "says it does and what it takes");
  assert.deepEqual(toolChange(old, { ...old, inputSchema: null }).now, [], "it takes nothing now");
  const reordered = `${old.inputSchema} `;
  assert.deepEqual(toolChange(old, { ...old, inputSchema: reordered }), { what: "takes", was: [old.inputSchema], now: [reordered] }, "never a change with nothing to show");
});

test("the card agrees only to the tool it shows, and the library preview names what to fill in", () => {
  const src = (f) => readFileSync(new URL(`../src/components/${f}`, import.meta.url), "utf8");
  assert.match(src("Chat/ChatPanel.tsx"), /keepMcpTools\(mcpServer\.id, mcpServer\.toolsFingerprint, mcpToolName\)/);
  assert.match(src("Zones/PackLibrary.tsx"), /Fill in afterwards in Settings → MCP: \{plainly\(it\.needs\.join/);
});
