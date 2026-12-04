// Sub-agents only when asked (0.24): the zone setting, the `/agents` prefix
// the per-message switch adds, and which providers get the first-run suggestion.

import test from "node:test";
import assert from "node:assert/strict";
import { agentsChipLabel, isPlanProvider, promptUsesAgents, setAgentsMode, withAgentsCommand, zoneAgentsMode } from "../src/lib/agentsMode.ts";

test("a zone's own setting wins; a silent zone follows the app default", () => {
  assert.equal(zoneAgentsMode('{"agents":"on_request"}', "auto"), "on_request");
  assert.equal(zoneAgentsMode('{"agents":"auto"}', "on_request"), "auto");
  assert.equal(zoneAgentsMode("{}", "on_request"), "on_request");
  assert.equal(zoneAgentsMode("{}", undefined), "auto");
  assert.equal(zoneAgentsMode("{bad", "auto"), "auto");
});

test("setting the mode keeps the rest of the config, and leaves bad JSON alone", () => {
  assert.deepEqual(JSON.parse(setAgentsMode('{"research":"always"}', "on_request")), { research: "always", agents: "on_request" });
  assert.equal(setAgentsMode("{bad", "auto"), "{bad");
});

test("the switch adds /agents once", () => {
  assert.equal(withAgentsCommand("review the parser"), "/agents review the parser");
  assert.equal(withAgentsCommand("/agents review"), "/agents review");
  assert.equal(withAgentsCommand("review /Agents"), "review /Agents");
  assert.equal(withAgentsCommand(""), "/agents");
});

test("the Compete item sends /agents compete, once", () => {
  assert.equal(withAgentsCommand("fix the parser", true), "/agents compete fix the parser");
  assert.equal(withAgentsCommand("/agents fix it", true), "/agents compete fix it");
  assert.equal(withAgentsCommand("/agents compete fix it", true), "/agents compete fix it");
  assert.equal(withAgentsCommand("fix /AGENTS", true), "fix /agents compete");
});

test("Claude Code and Codex plans get the suggestion; others don't", () => {
  assert.ok(isPlanProvider("cli://claude"));
  assert.ok(isPlanProvider("cli://codex"));
  assert.ok(!isPlanProvider("https://api.anthropic.com/v1"));
  assert.ok(!isPlanProvider("http://localhost:11434/v1"));
});

test("the header says agents wait to be asked, or that this turn asked", () => {
  assert.equal(agentsChipLabel("auto", true), null);
  assert.equal(agentsChipLabel("on_request", false), "agents on request");
  assert.equal(agentsChipLabel("on_request", true), "agents allowed");
});

test("a prompt that counts on sub-agents is caught; one that doesn't is not", () => {
  for (const p of ["Spawn a sub-agent per module.", "Use subagents for review", "call spawn_subagent", "Delegate to Sub Agents"]) {
    assert.ok(promptUsesAgents(p), p);
  }
  for (const p of ["You are a careful agent.", "", null, "subagentic"]) assert.ok(!promptUsesAgents(p), String(p));
});
