import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createReads } from "../src/lib/readAgain.ts";

const settle = async () => { for (let i = 0; i < 5; i++) await Promise.resolve(); };

test("a list that didn't come is asked for again, less and less often, until it does", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  let at = 0, off = false, fails = Infinity;
  const asked = { zones: [], boards: [] }, read = createReads(() => off);
  const ask = (key, no) => () => { asked[key].push(at); return asked[key].length > fails ? Promise.resolve() : no(); };
  const pass = async (s) => { for (let i = 0; i < s; i++) { at++; t.mock.timers.tick(1000); await settle(); } };
  await read("zones", ask("zones", () => Promise.reject(new Error("Failed to fetch"))));
  await read("boards", ask("boards", () => Promise.resolve(false)));
  await pass(20);
  assert.deepEqual(asked, { zones: [0, 1, 3, 7, 15], boards: [0, 1, 3, 7, 15] });
  await pass(600);
  assert.equal(asked.zones.length, 9, "not for ever");

  asked.zones = []; at = 0; fails = 2;
  await read("zones", ask("zones", () => Promise.reject(new Error("busy"))));
  await read("zones", ask("zones", () => Promise.reject(new Error("busy")))); // a reconnect meanwhile: one of them goes on
  await pass(60);
  assert.deepEqual(asked.zones, [0, 0, 1], "it came");

  asked.zones = []; at = 0; fails = Infinity;
  await read("zones", ask("zones", () => Promise.reject(new Error("Failed to fetch"))));
  off = true;
  await pass(60);
  assert.deepEqual(asked.zones, [0], "out of reach: the reconnect reads it");
});

test("a chat list that comes after a newer one is not used: it would take away a chat made since, and what was typed there (T378)", () => {
  const src = readFileSync(new URL("../src/store/app.ts", import.meta.url), "utf8");
  assert.match(src, /const mine = \+\+chatsAsked, read = await api\.listChats\(\);\s+if \(mine < chatsRead\) return;/);
});

test("a pasted Korean page fits in the address a phone searches at, and no letter is cut in half (T378)", () => {
  const [, most, half] = /search_messages", \{ query: query\.slice\(0, ([\d_]+)\)\.replace\((\/.+\/), ""\)/.exec(readFileSync(new URL("../src/lib/tauri.ts", import.meta.url), "utf8"));
  const cut = Number(most.replace("_", "")), sent = (q) => q.slice(0, cut).replace(new RegExp(half.slice(1, -1)), "");
  assert.ok(encodeURIComponent(sent("한".repeat(20_000))).length < 65_000);
  assert.ok(sent("a".repeat(cut - 1) + "😀").isWellFormed());
});
