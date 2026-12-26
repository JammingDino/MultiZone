// The window's view state lives in the `ui` settings row (0.21), so the API
// can read and set it and the window follows.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { UI_KEYS, applyUiRow, getUi, loadUiRow, setUi } from "../src/lib/uiState.ts";

test("with no row yet the window's values go up; a row wins and a missing key is the default", async () => {
  setUi("sidebarWidth", 300);
  const sent = [];
  await loadUiRow({ getSetting: async () => null, patchSetting: async (k, p) => { sent.push(p); } });
  assert.equal(sent.length, 1);
  assert.equal(sent[0].sidebarWidth, 300);
  assert.equal(applyUiRow({ "study.quizMode": "list" }), null);
  assert.equal(getUi("study.quizMode"), "list");
  assert.equal(getUi("sidebarWidth"), undefined, "a key the row lacks is back at its default");
});

test("once moved up, a deleted row reads as the defaults rather than being written again", async () => {
  setUi("collapsedBranches", ["c1"]);
  const sent = [];
  await loadUiRow({ getSetting: async () => null, patchSetting: async (k, p) => { sent.push(p); } });
  assert.deepEqual(sent, []);
  assert.equal(getUi("collapsedBranches"), undefined);
});

test("a write goes to the row for a ui key, and stays local for any other", async () => {
  const sent = [];
  await loadUiRow({ getSetting: async () => JSON.stringify({}), patchSetting: async (k, p) => { sent.push([k, p]); } });
  setUi("collapsedProjects", ["p1"]);
  setUi("stacktrace:c1:x", true);
  assert.deepEqual(sent, [["ui", { collapsedProjects: ["p1"] }]]);
  assert.equal(getUi("stacktrace:c1:x"), true);
});

test("an unreadable row is rewritten from what the window has, not thrown", async () => {
  setUi("forkScope", "visible");
  const sent = [];
  await loadUiRow({ getSetting: async () => "not json", patchSetting: async (k, p) => { sent.push(p); } });
  assert.equal(sent[0].forkScope, "visible");
});

test("every literal key the components persist is a ui key", () => {
  const files = [];
  const walk = (d) => { for (const f of readdirSync(d)) { const p = join(d, f); if (statSync(p).isDirectory()) walk(p); else if (p.endsWith(".tsx")) files.push(p); } };
  walk("src/components");
  const keys = files.flatMap((f) => [...readFileSync(f, "utf8").matchAll(/use(?:PersistentSet|PersistentBool|PersistentChoice(?:<[^>]*>)?)\(\s*"([^"]+)"/g)].map((m) => m[1]));
  assert.ok(keys.length >= 8, `found ${keys.length}`);
  for (const k of keys) assert.ok(UI_KEYS.includes(k), `${k} is not in UI_KEYS, so the API cannot reach it`);
});

test("the route docs name every ui key, so an agent can find them", () => {
  const routes = readFileSync("src-tauri/src/api/routes.rs", "utf8");
  for (const k of UI_KEYS) assert.ok(routes.includes(k), `${k} is missing from PATCH /api/settings/:key's docs`);
});

test("the row counts as read only once it has been, so a stale cache decides nothing", async () => {
  const fresh = await import("../src/lib/uiState.ts?fresh"); // the flag is per window and never goes back
  await fresh.loadUiRow({ getSetting: async () => { throw new Error("away"); }, patchSetting: async () => {} });
  assert.equal(fresh.uiRowRead(), false);
  await fresh.loadUiRow({ getSetting: async () => "{}", patchSetting: async () => {} });
  assert.equal(fresh.uiRowRead(), true);
});

test("what was folded while the computer was out of reach stays folded, and goes up when it is back", async () => {
  const ui = await import("../src/lib/uiState.ts?offline");
  let row = { collapsedProjects: ["p1"] }, away = false;
  const api = { getSetting: async () => JSON.stringify(row), patchSetting: async (_k, p) => { if (away) throw new TypeError("Failed to fetch"); row = { ...row, ...p }; } };
  await ui.loadUiRow(api);
  away = true;
  ui.setUi("collapsedProjects", ["p1", "p2"]);
  await new Promise((r) => setTimeout(r));
  away = false;
  row.sidebarWidth = 320; // and another window's change is taken over
  await ui.loadUiRow(api);
  assert.deepEqual(ui.getUi("collapsedProjects"), ["p1", "p2"]);
  assert.equal(ui.getUi("sidebarWidth"), 320);
  await new Promise((r) => setTimeout(r));
  assert.deepEqual(row.collapsedProjects, ["p1", "p2"]);
  row = { collapsedProjects: [] }; // changed elsewhere since: ours is up, so theirs counts
  await ui.loadUiRow(api);
  assert.deepEqual(ui.getUi("collapsedProjects"), []);
});

test("a row asked for before a press doesn't undo it", async () => {
  const ui = await import("../src/lib/uiState.ts?race");
  let sent;
  await ui.loadUiRow({ getSetting: async () => "{}", patchSetting: () => new Promise(() => {}) });
  const reading = ui.loadUiRow({ getSetting: () => new Promise((r) => { sent = r; }), patchSetting: () => new Promise(() => {}) });
  ui.setUi("collapsedProjects", ["p9"]);
  sent("{}");
  await reading;
  assert.deepEqual(ui.getUi("collapsedProjects"), ["p9"]);
});
