// Pairing (Remote/PairingScreen.tsx), the saved computers (lib/remote) and the bar of waiting approvals.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { listConnections, saveConnection, setConnectionName } from "../src/lib/remote/connections.ts";

const read = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8");
const screen = read("components/Remote/PairingScreen.tsx");

test("the name given last is the one the saved computer shows", () => {
  const kept = new Map();
  globalThis.localStorage = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => kept.set(k, v), removeItem: (k) => kept.delete(k) };
  saveConnection({ id: "d", baseUrl: "http://a:1", token: "t", deviceName: "This device", label: "a:1" });
  setConnectionName("d", "My phone");
  assert.equal(listConnections()[0].deviceName, "My phone");
  assert.match(read("lib/remote/transport.ts"), /setConnectionName\(session\.deviceId, name\);\s*session = fromSaved\(\);/);
});

test("a code that has run out leads back to asking for a new one, in the words the computer uses", () => {
  const [, words] = screen.match(/if \(\/(.+)\/\.test\(why\)\) \{ setAsked\(false\)/);
  const dead = new RegExp(words), rust = readFileSync(new URL("../src-tauri/src/remote/pairing.rs", import.meta.url), "utf8");
  const said = (r) => rust.match(new RegExp(`Refusal::${r} => "((?:[^"\\\\]|\\\\.)+)"`))[1];
  for (const r of ["NoWindow", "Expired", "Burned"]) assert.match(said(r), dead);
  assert.doesNotMatch(said("WrongCode"), dead);
});

test("a code already on the computer's screen can be typed; only a computer that expects no device is said to", () => {
  const rust = readFileSync(new URL("../src-tauri/src/remote/pairing.rs", import.meta.url), "utf8");
  const words = (re) => new RegExp(screen.match(re)[1], "i");
  const showing = words(/setAsked\(\/(.+)\/i\.test\(why\)\)/), waiting = words(/notWaiting = \/(.+)\/i\.test\(why\)/);
  const said = [...rust.split("pub fn request_code")[1].split("\n}\n")[0].matchAll(/"(your computer [^\n]+)"/g)].map((m) => m[1]);
  assert.deepEqual(said.map((w) => [showing.test(w), waiting.test(w)]), [[true, false], [false, true]]);
  assert.match(screen, /disabled=\{!asked\}/);
  assert.match(screen, /: !idle \? \(\s*<>There is no code yet/);
});

test("a nearby computer is listed by its name", () => assert.match(screen, /\{d\.machine \|\| d\.address\}/));

test("a link's code is tried once, and a search never replaces a typed address", () => {
  assert.match(screen, /function leaveCode\(\) \{\s*setLinkCode\(null\)/);
  assert.match(screen, /setBaseUrl\(\(typed\) => typed \|\| list\[0\]\.baseUrl\)/);
});

test("a browser paired with the computer it came from is not offered another", () => {
  assert.match(read("components/Remote/ConnectionBanner.tsx"), /!isLocalBrowser\(\) && !browserRemoteOrigin\(\) && \(/);
  assert.match(read("components/Settings/RemoteAccess.tsx"), /!browserRemoteOrigin\(\) \? \([\s\S]{0,200}disconnect\(\)/);
});

test("an answer that didn't reach the agent says so; one given elsewhere first is no error", () => {
  assert.match(read("components/Remote/ApprovalQueue.tsx"), /await goneIsDone\(api\.respondToolApproval[\s\S]{0,120}reportError\("Couldn't answer that"\)/);
});
