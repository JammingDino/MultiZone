// What the outside review found around other devices, projects and zones (T474), held to in the source; pairing itself is in pairing-screen.test.mjs.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8");

test("a service that didn't answer is not kept, whichever way Connect is left", () => {
  const form = read("components/Settings/tabs/ProvidersTab.tsx");
  const failed = form.split("async function onConnect()")[1].split("catch (e) {")[1].split("\n  }\n")[0];
  assert.match(failed, /goneIsDone\(api\.deleteProvider\(id\)\)/);
  assert.match(failed, /if \(gone\) \{[\s\S]*saves\.current = Promise\.resolve\(null\);[\s\S]*newId\.current = crypto\.randomUUID\(\);[\s\S]*setId\(null\)/);
  assert.match(form, /if \(!onConnected && \(timer\.current \|\| failed\.current\)\) void save\(\)/, "nor written again as the form goes");
  assert.match(form, /typed === preset\?\.suggestedModel/, "one service's suggestion is not left on another");
});

test("remote access says what is not encrypted, and warns of an address on the internet", () => {
  const page = read("components/Settings/RemoteAccess.tsx");
  assert.match(page, /at\?\.private && !overTailscale\(at\) && " What they send over your network is not encrypted; over Tailscale HTTPS, below, it is\."/);
  assert.match(page, /lanOn && at && !at\.private && \([\s\S]{0,400}can be reached from the internet/);
  // The name is what the computer gives a Tailscale address.
  assert.match(readFileSync(new URL("../src-tauri/src/remote/discovery.rs", import.meta.url), "utf8"), /format!\("Tailscale \(\{\}\)"/);
  assert.match(page, /toggle\(true, true\)[\s\S]{0,300}Try again/);
  assert.match(page, /if \(again\) await setAppSettings\(\{ apiTailnetHttps: false \}\);\s*await setAppSettings\(\{ apiTailnetHttps: v \}\)/);
});

test("the zone library says why Install is off, reads links through the app, and leaves Claude Code to computers", () => {
  const lib = read("components/Zones/ZoneLibrary.tsx");
  assert.equal(lib.match(/<NeedsModel \/>/g).length, 2, "the list and a zone's own page");
  assert.match(lib, /!phoneStandalone\(\) && \(\s*<NavItem\s*active=\{view === "claude"\}/);
  assert.match(lib, /await api\.fetchZoneLink\(url\)/);
  assert.doesNotMatch(lib, /\bfetch\(/);
});

test("an agent's chat has no Move to project of its own, and deleting a project says what its memories become", () => {
  assert.match(read("components/Sidebar/ChatList.tsx"), /moveItems = menuChat\?\.initiatedByZoneId && allChats\.some\(\(c\) => c\.id === menuChat\.parentChatId\) \? \[\]/);
  assert.match(read("components/common/ConfirmDelete.tsx"), /Its memories stay in Settings → Memory, but no chat uses them until you move them there\./);
});
