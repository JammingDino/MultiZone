// Keys are named as the computer's own keyboard has them: menus on Windows read "CtrlC" and "⌘⇧B" (T253).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";

test("on Windows the key in a menu reads Ctrl+C", async () => {
  Object.defineProperty(globalThis, "navigator", { value: { platform: "Win32" }, configurable: true });
  const { MOD_KEY } = await import("../src/lib/shortcuts.ts");
  assert.equal(`${MOD_KEY}C`, "Ctrl+C");
});

test("no screen names a Mac's key without asking which computer it is", () => {
  const src = new URL("../src/components/", import.meta.url);
  const bare = readdirSync(src, { recursive: true }).filter((f) => f.endsWith(".tsx")).flatMap((f) =>
    readFileSync(new URL(f.replaceAll("\\", "/"), src), "utf8").split("\n")
      .filter((l) => /[⌘⌥⇧]/.test(l) && !/IS_MAC|on Mac|Ctrl\/⌘|^\s*(\/\/|\*|\/\*)/.test(l)).map((l) => `${f}: ${l.trim().slice(0, 80)}`));
  assert.deepEqual(bare, []);
});

test("the Layout menu names no key where there is no keyboard", () => {
  assert.match(readFileSync(new URL("../src/components/TitleBar.tsx", import.meta.url), "utf8"), /\{i\.hint && <span className="[^"]*coarse:hidden/);
});
