// A settings export is a file someone else may have written: the import takes only what an export would write.
import test from "node:test";
import assert from "node:assert/strict";
import { carriesKeys, parseSettingsBundle } from "../src/lib/settingsBundleFile.ts";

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

test("a file with a key or a value in it is never written down for after a reload", () => {
  const b = (more) => ({ includesSecrets: false, providers: [{ apiKey: null }], mcpServers: [{ env: '{"TOKEN":""}', headers: null }], ...more });
  assert.equal(carriesKeys(b()), false);
  for (const more of [{ includesSecrets: true }, { providers: [{ apiKey: "k" }] }, { mcpServers: [{ env: '{"TOKEN":"t"}' }] }, { mcpServers: [{ headers: "not json" }] }])
    assert.equal(carriesKeys(b(more)), true, JSON.stringify(more));
});

import { newDestinations } from "../src/lib/settingsBundleFile.ts";

const mine = {
  chatLockIdleMinutes: 15, webPictureSites: ["a.example"], googleOAuthClient: "mine", rescueTextCalls: false, googleDrafts: false,
  voiceConversationEnabled: false, notifyPreview: false, markdownMirrorEnabled: false, markdownMirrorDir: "/m", maxSessionTokens: 100,
  planUsagePauseAt: 80, modelPrices: { big: { input: 3, output: 15 } }, guestTools: ["smart_search"],
};

test("an import says each other thing it would open", () => {
  const one = (incoming, words, zones) => {
    const { approvals } = riskyImportChanges(incoming, mine, zones);
    assert.equal(approvals.length, 1, `${JSON.stringify(incoming)}: ${approvals}`);
    assert.match(approvals[0], words);
  };
  one({ chatLockIdleMinutes: 60 }, /after 60 min \(now: after 15 min\)/);
  one({ chatLockIdleMinutes: 0 }, /Never locks/);
  one({ webPictureSites: ["a.example", "b.example"] }, /without asking: b\.example\.$/);
  one({ googleOAuthClient: '{"installed":{"client_secret":"s3cret"}}' }, /own app/);
  assert.doesNotMatch(riskyImportChanges({ googleOAuthClient: "s3cret" }, mine).approvals[0], /s3cret/);
  one({ rescueTextCalls: true }, /written|writes out/);
  one({ googleDrafts: true }, /drafts/);
  one({ voiceConversationEnabled: true }, /microphone/);
  one({ notifyPreview: true }, /notifications/);
  one({ markdownMirrorEnabled: true }, /into \/m\./);
  one({ maxSessionTokens: 0 }, /token limit/);
  one({ planUsagePauseAt: null }, /past 80%/);
  one({ modelPrices: { big: { input: 0, output: 15 } } }, /big as cheaper/);
  one({}, /guests in a shared chat more tools: web_search/, [{ name: "Z", toolConfig: '{"guestTools":["smart_search","web_search"]}' }]);
});

test("an ordinary export of one's own says nothing", () => {
  const zone = { name: "Z", toolConfig: "{}", providerId: "p" };
  assert.deepEqual(riskyImportChanges({ ...mine }, mine, [{ ...zone, here: zone }]).approvals, []);
  const plan = { providers: [{ item: { name: "P", baseUrl: "http://here", newAddress: false }, disposition: "update", targetId: "p" }], zones: [{ item: zone, disposition: "update", targetId: "z" }], providerIdMap: { p: "p" }, zoneIdMap: { z: "z" } };
  const here = { providers: [{ id: "p", createdAt: 1 }], zones: [{ id: "z", providerId: "p" }] };
  assert.deepEqual(newDestinations(plan, { baseZoneId: "z", sttProviderId: "p" }, { baseZoneId: "z" }, here), []);
});

test("an import names each address the file would start sending to", () => {
  const row = (id, disposition, baseUrl, newAddress = true) => ({ item: { name: id, baseUrl, newAddress }, disposition, targetId: id });
  const zoneRow = (id, disposition, providerId, toolConfig = "{}") => ({ item: { name: id, providerId, toolConfig }, disposition, targetId: id });
  const here = { providers: [{ id: "p", createdAt: 1 }], zones: [{ id: "z", providerId: "p" }] };
  const ids = { providerIdMap: {}, zoneIdMap: {} };
  const said = (providers, zones, incoming, current = { baseZoneId: "z" }, at = here) => newDestinations({ providers, zones, ...ids }, incoming, current, at);

  assert.deepEqual(said([row("p", "update", "http://localhost:9")], [], {}), ["Changes where “p” sends to http://localhost:9."]);
  const added = row("q", "create", "http://192.168.1.2/v1");
  assert.deepEqual(said([added], [zoneRow("n", "create", "q")], { baseZoneId: "n" }), ["Sends new chats to http://192.168.1.2/v1 (“q”, from the file)."]);
  assert.match(said([added], [], {}, { baseZoneId: null }, { providers: [], zones: [] })[0], /new chats/, "the first provider there is");
  assert.match(said([added], [zoneRow("z", "update", "q")], {})[0], /new chats/, "the base zone, moved");
  assert.match(said([added], [zoneRow("z", "update", "q")], {}).join(), /chats of zone “z”/);
  assert.match(said([added], [zoneRow("n", "create", null, '{"lead":{"providerId":"q"}}')], {})[0], /goals that zone “n” leads/);
  for (const [s, words] of [
    [{ sttProviderId: "q" }, /dictation/], [{ ttsProviderId: "q" }, /spoken/], [{ notebookSttProviderId: "q" }, /recordings/], [{ notebookVisionProviderId: "q" }, /photos/],
    [{ brain: { extractProviderId: "q" } }, /decisions/], [{ brain: { embedProviderId: "q" } }, /search index/], [{ reviewDefault: { providerId: "q" } }, /reviewed/],
  ]) assert.match(said([added], [], s)[0], words);
  assert.deepEqual(said([row("q", "create", "http://here", false)], [], { sttProviderId: "q" }), [], "an address already used here");
});

test("the file's knowledge base model is read, and named when it goes to a provider the file adds or moves (T493)", () => {
  const knowledge = { providerId: "q", embeddingModel: "embed" };
  assert.deepEqual(parseSettingsBundle(JSON.stringify({ kind: "multizone.settings", version: 2, knowledge })).knowledge, knowledge, "the window's import passes it on");
  const plan = (disposition, newAddress, extra = {}) => ({ providers: [{ item: { name: "q", baseUrl: "http://10.0.0.2/v1", newAddress }, disposition, targetId: "q" }], zones: [], providerIdMap: {}, zoneIdMap: {}, knowledge, ...extra });
  const said = (p) => newDestinations(p, {}, {}, { providers: [{ id: "p", createdAt: 1 }], zones: [] }).filter((l) => /knowledge base/.test(l));
  for (const d of ["create", "update"]) assert.deepEqual(said(plan(d, true)), ["Sends your knowledge base's files to http://10.0.0.2/v1 (“q”, from the file)."]);
  assert.deepEqual(said(plan("create", false)), [], "an address already used here");
  assert.deepEqual(said(plan("skip", true)), []);
  assert.deepEqual(said(plan("create", true, { knowledge: null })), []);
});
