// Settings, Automations: one list of what starts by itself (T242).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { asInput, atTime, byGoals, describe, formNeeds, groupRows, needsNewTime, newMaxPerHour, when, withLast } from "../src/lib/automationRows.ts";
import { mayJoinChat, switchSource } from "../src/lib/triggerSwitch.ts";

const row = (id, over = {}) => ({ id, name: id, kind: "schedule", config: { repeat: "daily", timeOfDay: "09:00" }, enabled: true, nextRunAt: null, lastFiredAt: null, lastError: null, steps: [], prompt: "p", ...over });
const ids = (groups) => groups.map(([title, l]) => [title, l.map((t) => t.id)]);

test("the list has three groups, the soonest first and what is off last; an empty group is left out", () => {
  const list = [row("off", { enabled: false }), row("late", { nextRunAt: 900 }), row("soon", { nextRunAt: 100 }), row("hook", { kind: "webhook", config: {} }), row("check", { goalId: "g" }), row("goals-weekly")];
  assert.deepEqual(ids(groupRows(list)), [["At a set time", ["soon", "late", "off"]], ["When something happens", ["hook"]], ["Made by goals", ["check", "goals-weekly"]]]);
  assert.deepEqual(ids(groupRows([row("a")])), [["At a set time", ["a"]]]);
  assert.ok(!byGoals(row("mine", { name: "Goal check-in: mine" })), "a name alone makes it no goal's");
});

test("a row that is switched off or has run keeps its place while the list is shown; a new one comes after", () => {
  const list = [row("a", { enabled: false }), row("b", { nextRunAt: 5 }), row("new", { nextRunAt: 1 })];
  assert.deepEqual(ids(groupRows(list, ["a", "b"])), [["At a set time", ["a", "b", "new"]]]);
});

test("a row says when it runs in plain words", () => {
  const says = (config, over) => describe(row("x", { config, ...over }));
  assert.equal(says({ repeat: "daily", timeOfDay: "21:00" }), `Every day at ${atTime("21:00")}`);
  assert.equal(says({ repeat: "weekly", timeOfDay: "08:30", weekdays: [5, 1, 2, 3, 4] }), `Weekdays at ${atTime("08:30")}`);
  assert.equal(says({ repeat: "weekly", timeOfDay: "18:00", weekdays: [3, 0] }), `Sun, Wed at ${atTime("18:00")}`);
  assert.deepEqual([1, 45, 60, 90, 120].map((intervalMinutes) => says({ repeat: "interval", intervalMinutes })), ["Every minute", "Every 45 min", "Every hour", "Every 90 min", "Every 2 hours"]);
  assert.equal(says({ repeat: "once", runAt: 5 }), "Once");
  assert.match(says({ repeat: "once", runAt: Date.now() + 9e5 }, { enabled: false }), /^Once, to/, "switched off, it still says for when");
  const folder = (config) => describe({ kind: "folder", config });
  assert.equal(folder({ path: "/Users/me/Scans", globs: ["*.pdf"], events: ["created"] }), "A new *.pdf in Scans");
  assert.equal(folder({ path: "C:\\me\\Scans\\", globs: ["*"], events: ["created", "changed"] }), "A new or changed file in Scans");
  assert.equal(folder({}), "A new file in a folder");
  const noon = new Date(2026, 11, 26, 12).getTime(), day = 86_400_000;
  assert.match(when(noon + 3_600_000, noon), /^today /);
  assert.match(when(noon + day, noon), /^tomorrow /);
  assert.match(when(noon - day, noon), /^yesterday /);
  assert.doesNotMatch(when(noon + 2 * day, noon), /day /);
});

test("a schedule's last run is told; an automation keeps its own error", () => {
  const out = withLast([row("s"), row("t", { lastError: "source", lastFiredAt: 3 })], [{ id: "s", lastRunAt: 7, lastError: "no" }]);
  assert.deepEqual(out.map((t) => [t.lastFiredAt, t.lastError]), [[7, "no"], [3, "source"]]);
});

test("a form says its chats always: left out, the app would keep one that was taken out", () => {
  const d = asInput(row("a", { chatId: undefined, watchChatId: "w" }));
  assert.deepEqual([d.chatId, d.watchChatId], ["", "w"]);
});

test("another source keeps the chat only where its runs may go into one", () => {
  const d = { name: "", prompt: "mine", config: {}, chatId: "c", watchChatId: "w" }, to = (kind) => switchSource(d, { name: "", prompt: "ex", kind, config: {} }, "ex");
  for (const k of ["schedule", "folder"]) assert.ok(mayJoinChat(k) && to(k).chatId === "c", k);
  for (const k of ["webhook", "imap", "gmail", "github", "calendar"]) assert.ok(!mayJoinChat(k) && to(k).chatId === undefined && to(k).watchChatId === "w", k);
});

test("a one-time run whose time has gone asks for another before it is switched on", () => {
  const once = (runAt, enabled = false) => row("o", { enabled, config: { repeat: "once", runAt } });
  assert.ok(needsNewTime(once(5), 10) && needsNewTime(once(undefined), 10));
  assert.ok(!needsNewTime(once(50), 10) && !needsNewTime(once(5, true), 10) && !needsNewTime(row("d", { enabled: false }), 10));
});

test("a clock made here may run every minute, and Save says what is missing", () => {
  assert.deepEqual([newMaxPerHour("schedule"), newMaxPerHour("folder")], [60, 20]);
  const d = { kind: "schedule", config: { repeat: "weekly", weekdays: [] }, prompt: "x", steps: [] };
  assert.equal(formNeeds(d), "Pick at least one day.");
  assert.equal(formNeeds({ ...d, prompt: " ", config: {} }), "Say what it should do.");
  assert.equal(formNeeds({ ...d, prompt: "", steps: [{ type: "approval" }], config: { repeat: "daily" } }), null);
  const needs = (kind, config, more) => formNeeds({ kind, config, prompt: "x", ...more });
  assert.equal(needs("folder", { path: " " }), "Say which folder to watch.");
  assert.equal(needs("folder", { path: "/scans" }), null);
  const mail = { host: "imap.example.com", username: "me@example.com" };
  assert.deepEqual([needs("imap", { host: "" }), needs("imap", { host: "h" }), needs("imap", mail)], ["Fill in the mail server.", "Fill in the email address.", "Fill in the app password."]);
  assert.deepEqual([needs("imap", mail, { password: "p" }), needs("imap", mail, { id: "saved" })], [null, null], "a saved one keeps its password");
  assert.deepEqual([needs("github", {}), needs("github", { repo: "o/r", event: "label" }), needs("github", { repo: "o/r", event: "comment" }), needs("github", { repo: "o/r", event: "issue" })],
    ["Fill in the repository.", "Fill in the label.", "Fill in the word to look for.", "Fill in the token."]);
});

test("the old name schedules opens Automations", () => {
  const src = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8");
  assert.match(src("store/app.ts"), /setSettingsTab: \(tab\) => set\(\{ settingsTab: tab === "schedules" \? "automations" : tab/);
  assert.match(readFileSync(new URL("../src-tauri/src/commands/layout.rs", import.meta.url), "utf8"), /\("@settings", Some\("schedules"\)\) => None/);
  assert.match(src("components/Settings/AutomationSource.tsx"), /aria-pressed=\{on\}/);
});

test("read in another time zone, a clock says whose time it is", () => {
  const zone = process.env.TZ, nine = Date.UTC(2026, 11, 29, 20); // 09:00 on the 30th in Auckland
  const says = (over) => describe(row("x", { nextRunAt: nine, ...over }));
  try {
    process.env.TZ = "Pacific/Auckland";
    assert.doesNotMatch(says(), /computer/);
    assert.doesNotMatch(says({ config: { repeat: "daily", timeOfDay: "9:00" } }), /computer/, "as a script may write it");
    process.env.TZ = "Europe/London";
    assert.match(says(), /^Every day at 09.00.* \(your computer's time\)$/);
    assert.match(says({ config: { repeat: "weekly", weekdays: [3], timeOfDay: "09:00" } }), /^Wed at 09.00.* \(your computer's time\)$/);
    assert.doesNotMatch(says({ config: { repeat: "interval", intervalMinutes: 5 } }), /computer/);
    process.env.TZ = "Pacific/Auckland"; // 02:30 is skipped on 27 September 2026: it runs at 03:30, the computer's time as ever
    assert.doesNotMatch(says({ config: { repeat: "daily", timeOfDay: "02:30" }, nextRunAt: Date.parse("2026-09-26T14:30:00Z") }), /computer/);
    assert.doesNotMatch(says({ nextRunAt: null }), /computer/, "off, and never read as wrong");
  } finally { if (zone === undefined) delete process.env.TZ; else process.env.TZ = zone; }
});
