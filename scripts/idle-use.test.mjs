import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { idleUse } from "../src/lib/idleUse.ts";

const on = {}, page = { visibilityState: "visible", hasFocus: () => page.visibilityState === "visible", addEventListener: (n, f) => { on[n] = f; }, documentElement: { toggleAttribute() {} } };
globalThis.document = page;
globalThis.window = { addEventListener() {} };
const { whenSeen } = await import("../src/lib/appActivity.ts");
const see = (yes) => { page.visibilityState = yes ? "visible" : "hidden"; on.visibilitychange(); };

test("what each state used is added up for the state it was used in", async () => {
  let at = 0, state = "In front", page = 100; const asked = new Map(), use = idleUse({ state: () => state, processes: async () => [{ kind: "app", cpu: 0, mb: 60 }, { kind: "page", cpu: page, mb: 200 }], asked: () => asked, moving: () => ["a spinner"], now: () => at });
  await use.look();
  at += 60_000; page += 4800; asked.set("list_terminals", 15); await use.look(); // a minute in front: 8% of one processor, 1% of eight
  at += 30_000; state = "Behind another window"; await use.look();
  at += 60_000; await use.look();
  assert.deepEqual(use.lines(8), [
    "In front: 2 min, processor 0.7% (app 0.0%, page 0.7%), 260 MB; moving: a spinner; asked: list_terminals 10 a minute",
    "Behind another window: 60 s, processor 0.0% (app 0.0%, page 0.0%), 260 MB; moving: a spinner; asked: nothing",
  ]);
  at += 8 * 3600_000; page += 1000; await use.look();
  assert.equal(use.lines(8).length, 2);
  assert.match(use.lines(8)[1], /60 s/, "a night asleep is nobody's use");
});

test("where the system can't say, the report still says what moved and what was asked", async () => {
  let at = 0; const use = idleUse({ state: () => "In front", processes: async () => { throw new Error("no such command"); }, asked: () => new Map(), moving: () => [], now: () => at });
  await use.look(); at += 5000; await use.look();
  assert.deepEqual(use.lines(8), ["In front: 5 s; moving: nothing; asked: nothing"]);
});

// Endless motion redraws the whole window as often as the screen refreshes, for as long as it is up: 240 times a second on a
// fast one. steps() says how often it needs to.
test("no endless animation follows the screen", () => {
  const src = new URL("../src/", import.meta.url), loose = [];
  // Shown only while something short runs.
  const BRIEF = ["mz-indeterminate"];
  for (const f of readdirSync(src, { recursive: true })) if (/\.(css|tsx?)$/.test(f)) {
    const text = readFileSync(new URL(f.replaceAll("\\", "/"), src), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
    for (const [line] of text.matchAll(/(?:animation|--animate-[\w-]+)\s*:[^;\n]*\binfinite\b[^;\n]*/g)) if (!/steps\(/.test(line) && !BRIEF.some((n) => line.includes(n))) loose.push(`${f}: ${line}`);
    assert.ok(!/animate-(ping|bounce)\b/.test(text), `${f}: Tailwind's ping and bounce have no limit; add one in styles.css first`);
  }
  assert.deepEqual(loose, []);
});

// A timer that re-reads keeps the page and the app awake when nobody looks: usePoll stops while the window can't be seen.
test("no panel re-reads the app on a timer of its own", () => {
  const src = new URL("../src/components/", import.meta.url), own = [];
  for (const f of readdirSync(src, { recursive: true })) if (f.endsWith(".tsx")) for (const [line] of readFileSync(new URL(f.replaceAll("\\", "/"), src), "utf8").matchAll(/setInterval\((?:load|read|refresh|\(\) => void (?:load|refresh|read)\w*\(\)).*/g)) own.push(`${f}: ${line}`);
  // Once a minute at most, or only while macOS asks about a folder.
  assert.deepEqual(own.filter((l) => !/60_000/.test(l) && !l.startsWith("Workspace/FilesPanel")), []);
});

// The same for clocks and anything else on an interval: a new one goes through usePoll, or is named here with why it may run unseen.
test("nothing in a panel ticks while the window can't be seen", () => {
  const src = new URL("../src/components/", import.meta.url), own = {};
  for (const f of readdirSync(src, { recursive: true })) if (/\.tsx?$/.test(f)) { const n = readFileSync(new URL(f.replaceAll("\\", "/"), src), "utf8").split("setInterval(").length - 1; if (n) own[f.replaceAll("\\", "/")] = n; }
  assert.deepEqual(own, {
    "Board/chatCards.ts": 2, // the beat stops itself when hidden; an ask's time left, while one waits on a widget
    "Board/flow/link.tsx": 1, // while a line is being dragged
    "Chat/LockGate.tsx": 1, // locks a chat again though nobody looks
    "Chat/ReplayView.tsx": 1, // while a replay plays
    "Chat/ShareChat.tsx": 2, // guests are told the owner is there
    "Chat/useDictation.tsx": 2, // while the microphone is on
    "Settings/RemoteAccess.tsx": 1, // while a pairing code is up
    "Workspace/FileViewer.tsx": 1, // renews an open file's watch, only while its view is on screen and the window seen
    "Workspace/FilesPanel.tsx": 2, // twice a minute; and while macOS asks about a folder
    "Workspace/StudyPanel.tsx": 2, // once a minute
  });
});

// Reading a chat's use walks the whole chat: an automation answering every minute had the chat on screen read six times a run.
test("the context meter is read again for its own session's chats only", () => {
  const text = readFileSync(new URL("../src/lib/useContextUsage.ts", import.meta.url), "utf8");
  assert.match(text, /anyLive = useApp\(\(s\) => Object\.keys\(s\.streamingByChat\)\.some\(\(id\) => team\.has\(id\)\)\)/);
});

test("what an event asks to be read again waits while nobody can see it, and is read once when they can", () => {
  let reads = 0; const again = whenSeen(() => { reads++; });
  again(); again();
  assert.equal(reads, 2, "in view: at once, each time");
  see(false); again(); again(); again();
  assert.equal(reads, 2);
  see(true);
  assert.equal(reads, 3, "once for all of them");
  see(false); see(true);
  assert.equal(reads, 3, "nothing changed meanwhile: nothing to read");
});

// An automation that ran in the background had the hidden window read the home page, the sidebar's runs, tags and meters again, each run.
test("lists that follow goals and automations are not read again while the window can't be seen", () => {
  const src = new URL("../src/", import.meta.url), own = [];
  for (const f of readdirSync(src, { recursive: true })) if (/\.tsx?$/.test(f)) for (const line of readFileSync(new URL(f.replaceAll("\\", "/"), src), "utf8").split("\n")) if (/api\.on(Goals|Triggers)Changed\(/.test(line) && !/whenSeen\(/.test(line)) own.push(f.replaceAll("\\", "/"));
  assert.deepEqual(own.sort(), [
    "components/Board/chatCards.ts", // marks what changed, and reads it when the window is back
    "components/Chat/ChatPanel.tsx", "lib/useAppData.ts", // say on the desktop that something waits
  ]);
});
