import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { besides, planIntake, withShared } from "../src/lib/shareIntake.ts";

test("nothing waiting, and shortcuts", () => {
  assert.equal(planIntake({}).kind, "none");
  assert.equal(planIntake(null).kind, "none");
  assert.equal(planIntake({ action: "chat" }).kind, "chat");
  assert.equal(planIntake({ action: "board" }).kind, "board");
});

test("a tapped notice names its chat by the notice's id", () => {
  assert.deepEqual(planIntake({ action: "notice", note: 7 }), { kind: "notice", note: 7 });
  assert.equal(planIntake({ action: "notice" }).kind, "none");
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

test("a share goes under a message half written, never in its place", () => {
  assert.equal(withShared("Dear Ana, ", "https://x.test"), "Dear Ana,\n\nhttps://x.test");
  assert.equal(withShared("Dear Ana, ", ""), "Dear Ana, "); // only files
  assert.equal(withShared(" ", "https://x.test"), "https://x.test");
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

test("a new chat opened while a message leaves starts with what was staged since, never with that message again (T462)", () => {
  assert.equal(besides("on its way ", "on its way "), "");
  assert.equal(besides(withShared("on its way ", "https://x.test"), "on its way "), "https://x.test");
  assert.equal(besides("Sum up the day", "Sum"), "Sum up the day", "a saved prompt in its place");
  assert.equal(besides("a prompt", ""), "a prompt");
});
