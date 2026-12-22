// A settings export is a file someone else may have written: the import takes only what an export would write.
import test from "node:test";
import assert from "node:assert/strict";
import { parseSettingsBundle } from "../src/lib/settingsBundleFile.ts";

const file = (appSettings) => JSON.stringify({ kind: "multizone.settings", version: 2, appSettings });

test("a settings blob that is not an object imports as no preferences", () => {
  assert.deepEqual(parseSettingsBundle(file("apiToken")).appSettings, {});
  assert.deepEqual(parseSettingsBundle(file(["x"])).appSettings, {});
});

test("a truncated, foreign or newer file is refused", () => {
  assert.throws(() => parseSettingsBundle(file({}).slice(0, 20)), /valid JSON/);
  assert.throws(() => parseSettingsBundle("{}"), /isn't a MultiZone settings export/);
  assert.throws(() => parseSettingsBundle(JSON.stringify({ kind: "multizone.settings", version: 99 })), /newer/);
});

test("zones from a file written before the library link match the library by name; a 074+ file's are kept", () => {
  const zones = [{ id: "a", name: "Data Analyst" }, { id: "b", name: "Mine", libraryEntryId: null }, { id: "c", name: "Coder", libraryEntryId: "curated-coder" }];
  const b = parseSettingsBundle(JSON.stringify({ kind: "multizone.settings", version: 2, zones }));
  assert.deepEqual(b.zones.map((z) => z.libraryEntryId), ["by-name", null, "curated-coder"]);
});

import { pastYourRules, riskyImportChanges } from "../src/lib/settingsBundleFile.ts";

test("an import that loosens approvals lists what it loosens, and tightening is quiet", () => {
  const current = {
    autoApproveLevel: "safe",
    protectGit: true,
    planEntry: "ask",
    approvals: { categories: { shell: false }, shellAllow: ["git status"], shellDeny: ["git push"], editAllow: [], editDeny: ["/etc"] },
  };
  const loose = riskyImportChanges({
    autoApproveLevel: "all",
    protectGit: false,
    planEntry: "auto",
    approvals: { categories: { edit: true }, shellAllow: ["git status", "rm"], shellDeny: [], editAllow: ["/"] },
  }, current).approvals.join("\n");
  for (const re of [/approve every tool/, /edit tools without asking/, /Stops always asking about shell/, /`rm`/, /Stops refusing these commands: `git push`/, /Edits these paths without asking: `\/`/, /Stops refusing edits in: `\/etc`/, /\.git/, /plan mode/]) {
    assert.match(loose, re);
  }
  assert.doesNotMatch(loose, /git status/);
  const tight = riskyImportChanges({ autoApproveLevel: "none", protectGit: true, approvals: { ...current.approvals, shellDeny: ["git push", "curl"] } }, current);
  assert.deepEqual(tight.approvals, []);
});

test("an import that turns the sandbox down, hands MCP commands to Claude or brings a zone with its own rules says so", () => {
  const says = (inc, cur, zones) => riskyImportChanges(inc, cur, zones).approvals;
  assert.deepEqual(says({ shellSandbox: "off", mcpCommandReview: "claude" }, {}), ["Turns the shell sandbox off.", "Lets Claude approve new MCP commands, instead of you."]);
  assert.deepEqual(says({ shellSandbox: "unattended" }, { shellSandbox: "always" }), ["Uses the shell sandbox for unattended runs only."]);
  assert.deepEqual(says({ shellSandbox: "always", mcpCommandReview: "ask" }, { shellSandbox: "off", mcpCommandReview: "claude" }), []);

  const loose = { name: "Coder", approvals: JSON.stringify({ categories: { shell: true }, editAllow: ["/"] }), toolConfig: JSON.stringify({ shell_sandbox: "off" }) };
  assert.deepEqual(says({}, {}, [loose]), ["Zone “Coder”: runs shell tools without asking.", "Zone “Coder”: edits these paths without asking: `/`.", "Zone “Coder”: turns the shell sandbox off."]);
  assert.deepEqual(says({}, {}, [{ ...loose, here: loose }]), [], "a zone that comes back as it is here is not news");
  const strict = { name: "Safe", approvals: JSON.stringify({ categories: { shell: false }, shellDeny: ["rm"] }), toolConfig: JSON.stringify({ shell_sandbox: "always" }) };
  assert.deepEqual(says({}, {}, [strict, { name: "Plain", approvals: null, toolConfig: "{}" }]), []);
  assert.deepEqual(says({}, {}, [{ name: "Safe", approvals: null, toolConfig: "{}", here: strict }]),
    ["Zone “Safe”: stops always asking about shell tools.", "Zone “Safe”: stops refusing these commands: `rm`.", "Zone “Safe”: uses the shell sandbox for unattended runs only."]);
});

test("an import names what else lets agents, guests or a zone do more", () => {
  const says = (inc, cur, zones) => riskyImportChanges(inc, cur, zones).approvals;
  assert.deepEqual(says({ approvals: { mcpAllow: ["a@1", "b@2"] } }, { approvals: { mcpAllow: ["a@1"], mcpDeny: ["c"] } }),
    ["Runs the tools of 1 MCP server without asking.", "Stops refusing the tools of 1 MCP server."]);
  assert.deepEqual(says({ reviewQueue: false, guestTools: ["smart_search", "render_chart", "bash"], webPictures: "show", shareGuestDailyCapUsd: 5 },
    { reviewQueue: true, guestTools: ["smart_search"], webPictures: "ask", shareGuestDailyCapUsd: 2 }),
    ["Stops holding edits for your review.", "Gives guests in a shared chat more tools: render_chart.", "Raises what all guests of a share together may spend to $5 a day (now: $2).", "Shows pictures from the web in answers without asking."]);
  assert.deepEqual(says({ reviewQueue: true, guestTools: ["smart_search"], webPictures: "never", shareGuestDailyCapUsd: 1, approvals: { mcpDeny: ["c"] } }, {}), []);

  const wide = { name: "Z", toolsEnabled: '["shell_exec","file_system"]', toolConfig: JSON.stringify({ shell_sandbox_allow: ["/out"], file_system: { allowed_roots: ["/in"] }, browser_profile: true, browser_show_unattended: true }) };
  assert.deepEqual(says({}, {}, [{ ...wide, here: { toolsEnabled: '["memory"]', toolConfig: "{}" } }]), [
    "Zone “Z”: lets sandboxed commands write in: `/out`.", "Zone “Z”: lets its file tools reach: `/in`.", "Zone “Z”: keeps its browser signed in between chats.",
    "Zone “Z”: opens a browser window on your screen in runs nobody watches.", "Zone “Z”: gains tools that run commands.", "Zone “Z”: gains tools that change files."]);
  assert.equal(says({}, {}, [wide]).length, 4, "a new zone's tools are not news");
  assert.deepEqual(says({}, {}, [{ ...wide, here: wide }]), []);
});

test("a zone's page says what it lets run past the user's own rules, and only that", () => {
  const zone = (approvals, toolConfig = {}) => ({ approvals: approvals && JSON.stringify(approvals), toolConfig: JSON.stringify(toolConfig) });
  const asks = { autoApproveLevel: "none", approvals: { categories: { web: true }, shellAllow: ["ls"], shellDeny: ["rm"] } };
  assert.deepEqual(pastYourRules(zone({ categories: { shell: true, web: true, edit: false }, shellAllow: ["ls", "curl"] }, { shell_sandbox: "off" }), asks),
    ["Runs shell tools without asking.", "Runs these commands without asking: `curl`.", "Turns the shell sandbox off."]);
  assert.deepEqual(pastYourRules(zone({ categories: { shell: false, web: false }, shellDeny: ["git push"], planEntry: "manual" }, { shell_sandbox: "always" }), asks), [], "stricter rules");
  assert.deepEqual(pastYourRules(zone(null), asks), []);
  assert.deepEqual(pastYourRules(zone({ categories: { shell: true }, planEntry: "auto" }), { approvals: { categories: {} }, planEntry: "auto" }), [], "what the user's own settings already let run");
  assert.deepEqual(pastYourRules(zone({ categories: { shell: true } }), { approvals: { categories: { shell: false } } }), ["Runs shell tools without asking."], "a choice of the user's");
  for (const app of [{}, { autoApproveLevel: "all", approvals: { categories: {} } }]) {
    assert.deepEqual(pastYourRules(zone({ categories: { submit: true, web: true } }), app), ["Submits forms, signs in and pays in its browser without asking."], "a submit asks unless you said otherwise");
  }
});

import { blankValues, keepLocalValues } from "../src/lib/settingsBundleFile.ts";

test("a file without secrets keeps MCP env and header names but no values, and importing it keeps this install's", () => {
  const headers = JSON.stringify({ Authorization: "Bearer sk-live", "X-Team": "core" });
  const blank = blankValues(headers);
  assert.deepEqual(JSON.parse(blank), { Authorization: "", "X-Team": "" });
  assert.equal(blankValues(null), null);
  assert.equal(blankValues("not json"), null);
  // Over a row this install has: blanks take the local value, a value the file does carry wins.
  const merged = JSON.parse(keepLocalValues(JSON.stringify({ Authorization: "", "X-Team": "ops", New: "" }), headers));
  assert.deepEqual(merged, { Authorization: "Bearer sk-live", "X-Team": "ops", New: "" });
  assert.equal(keepLocalValues(null, headers), null);
  assert.equal(keepLocalValues(blank, null), blank);
});
