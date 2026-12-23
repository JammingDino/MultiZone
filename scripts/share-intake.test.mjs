import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { planIntake } from "../src/lib/shareIntake.ts";
import { incomingPairLink } from "../src/lib/remote/mapping.ts";

test("nothing waiting, and shortcuts", () => {
  assert.equal(planIntake({}).kind, "none");
  assert.equal(planIntake(null).kind, "none");
  assert.equal(planIntake({ action: "chat" }).kind, "chat");
  assert.equal(planIntake({ action: "board" }).kind, "board");
});

test("a shared link keeps its title; a file becomes a File", async () => {
  const p = planIntake({ action: "share", subject: "A page", text: "https://x.test", files: [{ name: "a.txt", mime: "text/plain", b64: btoa("hi") }], skipped: 2 });
  assert.equal(p.kind, "share");
  assert.equal(p.text, "A page\nhttps://x.test");
  assert.equal(p.files.length, 1);
  assert.equal(p.files[0].name, "a.txt");
  assert.equal(await p.files[0].text(), "hi");
  assert.match(p.note, /2 shared files were/);
});

test("a subject already in the text is not repeated", () => {
  assert.equal(planIntake({ action: "share", subject: "Hi", text: "Hi there" }).text, "Hi there");
});

test("the manifest takes shares and has the shortcuts", () => {
  const dir = new URL("../src-tauri/gen/android/app/src/main/", import.meta.url);
  const m = readFileSync(new URL("AndroidManifest.xml", dir), "utf8");
  for (const s of ["android.intent.action.SEND\"", "android.intent.action.SEND_MULTIPLE", "text/plain", "image/*", "application/pdf", "android.app.shortcuts", "singleTask"]) assert.ok(m.includes(s), s);
  const sc = readFileSync(new URL("res/xml/shortcuts.xml", dir), "utf8");
  assert.ok(sc.includes("NEW_CHAT") && sc.includes("NEW_BOARD"));
});

test("an install link names its https address; anything else is ignored", () => {
  const p = planIntake({ action: "install", text: "multizone://install?url=https%3A%2F%2Fexample.com%2Fa.mzpack.json" });
  assert.equal(p.kind, "install");
  assert.equal(p.from.href, "https://example.com/a.mzpack.json");
  for (const text of ["", "multizone://install", "multizone://install?url=http://example.com/p.json", "multizone://install?url=file:///etc/passwd",
    "multizone://install?url=https://u:p@example.com/p.json", `multizone://install?url=https://example.com/${"a".repeat(2000)}`])
    assert.equal(planIntake({ action: "install", text }).kind, "none", text.slice(0, 80));
});

test("an incoming pairing link must be a plain one", () => {
  assert.deepEqual(incomingPairLink("multizone://pair?host=192.168.1.5&port=8765&code=042317"), { baseUrl: "http://192.168.1.5:8765", code: "042317" });
  assert.deepEqual(incomingPairLink("multizone://pair?host=my-pc.local"), { baseUrl: "http://my-pc.local:8765", code: null });
  for (const bad of ["multizone://pair", "multizone://pair?port=1", "multizone://install?host=a.test", "https://pair?host=a.test",
    "multizone://pair?host=192.168.1.5%40evil.test", "multizone://pair?host=evil.test%2Fx", "multizone://pair?host=http://evil.test",
    "multizone://pair?host=a.test&port=0", "multizone://pair?host=a.test&port=99999", "multizone://pair?host=a.test&code=1",
    `multizone://pair?host=a.test&x=${"a".repeat(300)}`])
    assert.equal(incomingPairLink(bad), null, bad.slice(0, 80));
});
