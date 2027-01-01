// Saving an export: the place the dialog answered is what the app writes to, a phone's `content://` document included, and a
// save that fails reaches the user. A phone used to leave an empty file and say nothing.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { build } from "esbuild";

const root = new URL("..", import.meta.url).pathname;
const DOC = "content://com.android.providers.downloads.documents/document/msf%3A12";

async function load(entry) {
  const { outputFiles } = await build({ stdin: { contents: entry, resolveDir: root, loader: "ts" }, bundle: true, write: false, format: "esm", alias: { "@": root + "src" } });
  return import("data:text/javascript;base64," + Buffer.from(outputFiles[0].contents).toString("base64"));
}
/** The app's window, answering commands from `answers` (a value, or an Error to refuse with). */
function shell(answers) {
  const calls = [];
  globalThis.isTauri = true;
  globalThis.window = { __TAURI_INTERNALS__: { invoke: async (cmd, args) => { calls.push([cmd, args]); const a = answers[cmd]; if (a instanceof Error) throw a; return a; } } };
  return calls;
}

test("text and bytes go to the document the dialog made", async () => {
  const m = await load(`export * from "@/lib/saveFile"`);
  const calls = shell({ "plugin:dialog|save": DOC });
  assert.equal(await m.saveTextFile("a.md", "# hi"), true);
  assert.deepEqual(calls[1], ["write_export_file", { path: DOC, contents: "# hi" }]);
  assert.equal(await m.saveBytesFile("a.png", new Uint8Array([1, 2, 255])), true);
  assert.deepEqual(calls[3], ["write_export_bytes", { path: DOC, b64: "AQL/" }]);
});

test("cancelling writes nothing and is not a failure", async () => {
  const m = await load(`export * from "@/lib/saveFile"`);
  const calls = shell({ "plugin:dialog|save": null });
  assert.equal(await m.saveTextFile("a.md", "x"), false);
  assert.equal(await m.saveBytesFile("a.png", new Uint8Array(1)), false);
  assert.equal(calls.length, 2);
});

test("bytes become text only for a chosen place: not for a cancel, not in a browser", async () => {
  const m = await load(`export * from "@/lib/saveFile"`);
  const real = globalThis.btoa;
  globalThis.btoa = () => assert.fail("encoded for nothing");
  globalThis.document = { createElement: () => ({ click() {}, remove() {} }), body: { appendChild() {} } };
  try {
    shell({ "plugin:dialog|save": null });
    assert.equal(await m.saveBytesFile("a.png", new Uint8Array(1)), false);
    shell({ "plugin:dialog|save": new Error("no dialog here") });
    globalThis.isTauri = false;
    window.setTimeout = () => {};
    assert.equal(await m.saveBytesFile("a.png", new Uint8Array(1)), true);
  } finally { globalThis.btoa = real; delete globalThis.document; }
});

test("a failed save is reported", async () => {
  const m = await load(`export * from "@/lib/saveFile"; export * from "@/lib/reportError"`);
  const log = console.error; console.error = () => {};
  try {
    for (const answers of [
      { "plugin:dialog|save": DOC, write_export_file: new Error("no"), write_export_bytes: new Error("no") },
      { "plugin:dialog|save": new Error("no") }, // the dialog itself; in the app a browser download is no way out
    ]) {
      shell(answers);
      for (const save of [() => m.saveTextFile("a.md", "x"), () => m.saveBytesFile("a.png", new Uint8Array(1))]) {
        m.useReported.setState({ items: [] });
        await save().catch(m.reportError("Couldn't export the chat"));
        assert.equal(m.useReported.getState().items[0]?.context, "Couldn't export the chat");
      }
    }
  } finally { console.error = log; }
});

test("every file that saves an export reports a failure", () => {
  // zoneLibrary.ts and export.ts hand the failure up to InstalledZones.tsx and useChatExport.ts.
  const up = { "lib/zoneLibrary.ts": "components/Zones/InstalledZones.tsx", "lib/export.ts": "lib/useChatExport.ts" };
  const files = readdirSync(root + "src", { recursive: true }).filter((f) => /\.tsx?$/.test(f) && !f.endsWith("saveFile.ts"));
  const savers = files.filter((f) => /from "@\/lib\/saveFile"/.test(readFileSync(root + "src/" + f, "utf8")));
  assert.ok(savers.length >= 8);
  for (const f of savers) assert.match(readFileSync(root + "src/" + (up[f] ?? f), "utf8"), /reportError\("Couldn't (export|save)/, f);
});
