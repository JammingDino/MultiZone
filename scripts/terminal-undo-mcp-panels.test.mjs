// Terminals, undo and MCP settings (T304): what a second press or a lost connection used to
// break. Source checks: the behaviour itself was checked in a browser.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const src = (f) => readFileSync(new URL(`../src/components/${f}`, import.meta.url), "utf8");
const terminal = src("Chat/TerminalPanel.tsx");
const actions = src("Message/MessageActions.tsx");
const changes = src("Message/TurnChanges.tsx");
const mcp = src("Settings/tabs/McpTab.tsx");

test("a second Enter while a terminal opens does not start a second one", () => {
  assert.match(terminal, /if \(opening\.current\) return;\s*opening\.current = true;[\s\S]*?finally \{\s*opening\.current = false;/);
});

test("a terminal goes on after a failed read, and keeps a line that could not be sent", () => {
  assert.match(terminal, /if \(alive\) onChanged\(\);\s*await new Promise\(\(r\) => setTimeout\(r, 2000\)\);/);
  assert.match(terminal, /setInput\(\(typed\) => typed \|\| body\)/);
});

test("a second press on Branch does not make a second branch, and files not put back are told", () => {
  assert.match(actions, /setBranching\(true\);[^\n]*\n\s*try \{\s*const later = await api\.checkpointsSinceMessage/);
  assert.match(actions, /\[n\("conflict"\), n\("skipped"\)\]/);
});

test("notes that close on a press are real buttons", () => {
  assert.doesNotMatch(actions, /role="button"/);
});

test("undoing a file you edited: a double click does not skip the warning, and a phone shows the file's name", () => {
  assert.match(changes, /<span className="narrow:sr-only @max-\[26rem\]:sr-only">\{checkpoint\.leftUnknown \? "may have changed since" : "changed since"\}<\/span>/);
  assert.match(changes, /\(!forced \|\| e\.detail < 2\) && onRevert\(forced\)/);
});

test("MCP servers: a failed change is told, an old fault report goes, and the controls have names", () => {
  for (const call of ["disconnectMcpServer(s.id)", "deleteMcpServer(s.id)", "setMcpToolDanger(toolId, level)"]) assert.ok(mcp.includes(`api.${call}.catch(reportError(`), call);
  assert.match(mcp, /async function connect[\s\S]{0,80}forgetDiagnosis\(s\.id\)/);
  assert.match(mcp, /aria-label=\{`How risky \$\{tool\.name\} is`\}/);
  assert.equal(mcp.match(/onClick=\{\(\) => setOpen\(\(v\) => !v\)\}\s*aria-expanded=\{open\}/g)?.length, 2);
});
