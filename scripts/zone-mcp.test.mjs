// The zone editor's MCP list: every server that is on is there, with its tools or with the
// reason it has none (16 Dec 2026: a phone showed a server connected and the zone form nothing).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { zoneMcpGroups, awaitingApproval } from "../src/lib/zoneMcp.ts";

const server = (o) => ({ id: "s", name: "S", enabled: true, tools: [], status: { state: "disconnected" }, trust: { state: "notNeeded" }, ...o });
const gap = (o) => zoneMcpGroups([server(o)])[0].gap;

test("a server with tools can be ticked, connected or not", () => {
  for (const state of ["connected", "connecting", "disconnected", "error"]) assert.equal(gap({ tools: [{ name: "echo" }], status: { state } }), null, state);
});

test("a server that is on but has no tools says why, and how to try again", () => {
  assert.equal(gap({}).fix, "retry");
  assert.equal(gap({ status: { state: "connected" } }).fix, "retry");
  assert.deepEqual(gap({ status: { state: "error", error: "bad token" } }), { text: "Couldn't connect, so its tools aren't known yet. bad token", fix: "retry" });
  assert.equal(gap({ status: { state: "connecting" } }).fix, null);
  assert.equal(gap({ trust: { state: "pending" } }).fix, "approve");
});

test("one that starts a program is never tickable on a phone, even with saved tools", () => {
  const g = gap({ tools: [{ name: "read" }], trust: { state: "needsComputer" } });
  assert.match(g.text, /Needs a computer/);
  assert.equal(g.fix, null);
});

test("a server that is off is left out, and an older computer's reply without `trust` still lists", () => {
  assert.deepEqual(zoneMcpGroups([server({ enabled: false })]), []);
  assert.equal(gap({ trust: undefined, tools: [{ name: "echo" }] }), null);
});

test("the zone form lists from here, with no phone exception of its own", () => {
  const form = readFileSync(new URL("../src/components/Zones/ZoneForm.tsx", import.meta.url), "utf8");
  assert.equal(form.match(/zoneMcpGroups\(mcpServers\)/g).length, 2);
  assert.doesNotMatch(form, /phoneStandalone\(\) \? \[\] : mcpServers/);
});

test("the notice to approve a server's command leaves out one that is turned off (T247)", () => {
  const s = (id, enabled, state) => ({ id, enabled, trust: { state } });
  assert.deepEqual(awaitingApproval([s("on", true, "pending"), s("off", false, "pending"), s("ok", true, "approved")]).map((x) => x.id), ["on"]);
});
