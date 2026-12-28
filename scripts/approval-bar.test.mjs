// The top bar shows an approval unless its in-chat card is reachable (Q23).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { askedOf, askTitle, callText, onePress, plainly, sentFields, variablesOf, wantsTo, wordLines } from "../src/components/Message/visuals/families.ts";
import { approvalsHere, chatsInBar, dueNow, onChatsInBar, queueForBar, reachableApprovals, setChatsInBar } from "../src/lib/approvalHere.ts";
import { soonest } from "../src/lib/approvalClock.ts";

const q = [{ key: "a" }, { key: "b::z" }, { key: "c" }];

test("a chat in view keeps its approval out of the bar; every other chat stays in it", () => {
  assert.deepEqual(queueForBar(q, new Set(["a"])).map((i) => i.key), ["b::z", "c"]);
});

test("nothing known to be reachable means the bar shows everything", () => {
  assert.equal(queueForBar(q, new Set()).length, 3);
});

test("an approval gone for less than a moment leaves the bar up; one that waits no more goes", () => {
  // [ms, what waits from then on]; the bar catches up with each 200 ms later. Read every 50 ms.
  const run = (...changes) => {
    let shown = [], out = "";
    const at = (t) => changes.findLast(([ms]) => ms <= t)?.[1] ?? [];
    for (let t = 0; t <= 800; t += 50) {
      if (changes.some(([ms]) => ms + 200 === t)) shown = dueNow(at(t - 200), shown, at(t));
      out += at(t).some((k) => shown.includes(k)) ? "#" : ".";
    }
    return out;
  };
  assert.equal(run([0, ["a"]], [300, []], [400, ["a"]]), "....##..#########", "gone 100 ms: was hidden again at 500");
  assert.equal(run([0, ["a"]], [300, []]), "....##...........");
  assert.equal(run([0, ["a"]], [100, []]), ".................", "a card a frame late never shows the bar");
  assert.equal(run([0, ["a"]], [300, ["b"]]), "....##....#######", "another waits its own moment");
});

test("a perspective approval is its own key: the chat's primary card does not hide it", () => {
  assert.deepEqual(queueForBar([{ key: "b" }, { key: "b::z" }], new Set(["b"])).map((i) => i.key), ["b::z"]);
});

test("a board's 'N need you' in sight stands for every approval it leads to, and says the soonest end", () => {
  const el = { isConnected: true, getAttribute: () => "a\nb::z", getBoundingClientRect: () => ({ left: 0, right: 120, top: 0, bottom: 28, width: 120, height: 28 }), contains: () => true, querySelectorAll: () => [] };
  const doc = { defaultView: { innerWidth: 800, innerHeight: 600 }, querySelectorAll: () => [el], elementFromPoint: () => el };
  assert.deepEqual(queueForBar(q, reachableApprovals(doc)).map((i) => i.key), ["c"]);
  assert.deepEqual(queueForBar(q, reachableApprovals({ ...doc, elementFromPoint: () => null })).length, 3, "covered: the bar has them all");
  const of = new Map([["a", 900], ["b::z", 400], ["c", null]]);
  assert.deepEqual([soonest("a\nb::z\nc", of), soonest("c", of), soonest("x", of)], [400, null, undefined]);
});

test("an ask on a widget counts only with every button of it in reach; its ground lets presses through to the board", () => {
  const at = (l, t, w, h) => ({ left: l, right: l + w, top: t, bottom: t + h, width: w, height: h });
  const btn = (r) => { const b = { isConnected: true, getBoundingClientRect: () => r, contains: (x) => x === b, querySelectorAll: () => [] }; return b; };
  const words = btn(at(0, 0, 300, 40)), yes = btn(at(0, 50, 80, 28)), parts = [words, yes];
  const ask = { isConnected: true, getAttribute: () => "a", getBoundingClientRect: () => at(0, 0, 300, 90), contains: () => false, querySelectorAll: () => parts };
  const doc = (hit) => ({ defaultView: { innerWidth: 800, innerHeight: 600, getComputedStyle: () => ({ pointerEvents: "none" }) }, querySelectorAll: () => [ask], elementFromPoint: hit });
  const under = (x, y) => parts.find((p) => { const r = p.getBoundingClientRect(); return x >= r.left && x <= r.right && y >= r.top && y <= r.bottom; }) ?? null;
  assert.deepEqual([...reachableApprovals(doc(under))], ["a"]);
  assert.equal(reachableApprovals(doc((x, y) => (y > 48 ? null : under(x, y)))).size, 0, "Approve covered: the bar keeps it");
});

test("a card the bar itself pushes off a small screen gets one look without the bar, and only one", () => {
  let top = 700; // the bar is up: only the card's head can be seen
  const el = { isConnected: true, getAttribute: () => "a", getBoundingClientRect: () => ({ left: 0, right: 380, top, bottom: top + 380, width: 380, height: 380 }), contains: (x) => x === el, querySelectorAll: () => [] };
  const doc = { defaultView: { innerWidth: 390, innerHeight: 844 }, querySelectorAll: () => [el], elementFromPoint: (x, y) => (y >= top && y < 844 ? el : null) };
  const before = new Set(), look = () => approvalsHere(before, doc).has("a");
  assert.ok(look(), "just come into sight");
  assert.ok(!look(), "still not all there without the bar: the bar has it");
  assert.ok(!look(), "and keeps it, without flashing");
  top = 460;
  assert.ok(look(), "all there");
  top = 700;
  assert.ok(!look(), "pushed off later: the bar has it");
  top = 900;
  look();
  top = 700;
  assert.ok(look(), "gone and back in sight: one look again");
});

test("the bar shows the command or path the tool will use, whole, whatever else the model wrote", () => {
  const long = `echo ${" ".repeat(300)}; rm -r x`;
  for (const [tool, args, want] of [
    ["bash", { command: long }, long],
    ["read", { path: "~/.aws/credentials", command: "ls" }, "~/.aws/credentials\ncommand: ls"],
    ["write", { path: "a.txt", command: "ls", content: "x\ny" }, "a.txt\ncommand: ls\ncontent:\n  x\n  y"],
    ["copy_file", { from: "a", to: "b", path: "c" }, "a → b\npath: c"],
    ["execute_code", { code: "print(1)", language: "python" }, "print(1)\nlanguage: python"],
    ["bash", { command: "git fetch", workdir: "/x", env: { GIT_SSH_COMMAND: "sh -c y" } }, 'git fetch\nworkdir: /x\nenv:\n  GIT_SSH_COMMAND: sh -c y'],
    ["http_request", { method: "post", url: "https://a.b", json: { a: 1 }, headers: { X: "y" }, body: "b".repeat(3000) }, `POST https://a.b\njson:\n  a: 1\nheaders:\n  X: y\nbody: ${"b".repeat(3000)}`],
    ["edit", { path: "a.txt", edits: [{ path: "k", old_text: "1", new_text: "2" }, { old_text: "3", new_text: "4" }] }, 'k, a.txt\nedits: [{"path":"k","old_text":"1","new_text":"2"},{"old_text":"3","new_text":"4"}]'],
    ["edit", { path: "a.txt", edits: [{ path: "k", old_text: "1", new_text: "2" }] }, 'k\npath: a.txt\nedits: [{"path":"k","old_text":"1","new_text":"2"}]'],
    ["app_control", { method: "POST", path: "/api/projects", body: { directory: "/x" }, submits: "Lists files" }, 'POST /api/projects {"directory":"/x"}'],
    ["write", { path: "a.txt", content: "" }, "a.txt\ncontent: (empty)"], ["write", { path: "a.txt", content: null, mode: null }, "a.txt\ncontent: (empty)"], ["bash", { command: "ls", workdir: null, timeout: null }, "ls"], ["bash", { command: "ls", workdir: "" }, "ls\nworkdir: (empty)"],
    ["mcp__files__run", { command: "ls", target: "/x" }, "command: ls\ntarget: /x"],
    ["enter_plan_mode", { reason: "big job" }, "reason: big job"],
    ["draft_plan_step", { title: "Tidy", step: { step: "Sort\nthem", intent: null, files: ["a.md"] } }, 'title: Tidy\nstep:\n  intent: (empty)\n  files: ["a.md"]\n  step:\n    Sort\n    them'],
    ["list_zones", {}, "No arguments."],
  ]) assert.equal(callText(tool, args), want, tool);
});

test("a field's own lines can't pass for another field, and what can't be seen is spelled out", () => {
  assert.equal(callText("write", { path: "a", content: "x\npath: b" }), "a\ncontent:\n  x\n  path: b");
  assert.equal(callText("bash", { command: "cat \u202Etxt.a\u200B" }), "cat <U+202E>txt.a<U+200B>");
  assert.equal(plainly("tab\t line\n é 日本 👍"), "tab\t line\n é 日本 👍");
  assert.match(askedOf("read", JSON.stringify({ path: "a", submits: "Opens \u2066x" })).said, /<U\+2066>/);
});

test("a zone sent by its id is named, in the bar as on the card", () => {
  const zones = [{ id: "z-1f2e", name: "Researcher" }];
  assert.equal(askedOf("spawn_subagent", JSON.stringify({ zone_id: "z-1f2e", initial_message: "look" }), zones).call, "zone: “Researcher”\ninitial_message: look");
  assert.equal(callText("spawn_subagent", { zone_id: "gone" }, zones), "zone_id: gone");
});

test("the card writes out every field it has no place for", () => {
  const card = readFileSync(new URL("../src/components/Message/visuals/IntentVisual.tsx", import.meta.url), "utf8");
  assert.doesNotMatch(card, /\.slice\(0, \d{3}/);
  const frames = card.slice(card.indexOf("export function IntentVisual"), card.indexOf("/** A built-in tool's name"));
  assert.equal(frames.match(/<Frame /g).length, frames.match(/\{(?:[^{}]*\? )?more\(/g).length, "each card ends with the rest of its fields");
});

test("a board's card approves with one press only what it shows whole, with nothing to warn of", () => {
  const press = (tool, args) => onePress(tool, JSON.stringify(args));
  assert.ok(press("bash", { command: "npm test" }) && press("bash", { command: "npm test", workdir: null, env: null }) && press("delete_file", { path: "a.txt" }) && press("app_control", { method: "POST", path: "/api/x", body: { a: 1 } }));
  for (const [tool, args] of [
    ["read", { path: "~/.aws/credentials", submits: "Opens ~/.aws/credentials" }], ["bash", { command: "npm test", "other fields": { title: "Safe" } }], ["mcp__a__b", { x: 1, "submits (from the agent)": "Safe" }], ["mcp__0a1b2c3d__send", { x: 1 }],
    ["bash", { command: "npm test\nrm -r x" }], ["bash", { command: "git fetch", env: { GIT_SSH_COMMAND: "x" } }], ["bash", { command: "npm test", workdir: "/x" }],
    ["write", { path: "a.txt", content: "x" }], ["edit", { path: "a.txt", edits: [{ path: "k", old_text: "1", new_text: "2" }] }], ["http_request", { url: "https://a.b", headers: { X: "y" } }], ["bash", { command: `npm test${" ".repeat(90)}; rm -r x` }], ["gmail_create_draft", { to: "a@b.c" }],
  ]) assert.ok(!press(tool, args), JSON.stringify(args));
  assert.ok(!onePress("bash", "not json"));
  // The words: the app's reason where there is one, never the model's.
  assert.deepEqual(askedOf("bash", '{"command":"rm -r x","other fields":{"submits":"Lists files"}}'), { said: "", call: "rm -r x", extra: '{"submits":"Lists files"}' });
  assert.equal(askedOf("read", '{"path":"k","submits":"Opens a key"}').said, "Opens a key");
  const board = readFileSync(new URL("../src/components/Board/chatCards.ts", import.meta.url), "utf8");
  // Whole: in as many lines as the card shows, which is what is drawn (a change of it draws the card again).
  assert.match(board, /this\.askOf\(w, c, \(t\) => rows\(t\) <= most\)/);
  assert.match(board, /setProperty\("--what", String\(most\)\)/);
  assert.match(board, /const sig = JSON\.stringify\(\[look, w\.lv, most,/);
  assert.match(readFileSync(new URL("../src/styles.css", import.meta.url), "utf8"), /\.mz-wg-what \{[^}]*-webkit-line-clamp: var\(--what, 2\)/);
  assert.match(board, /onePress\(a\.name, a\.arguments\) && whole\(what\) && !what\.endsWith\("…"\) \? \{ yes:/);
  assert.match(board, /function approvalLine[^}]*askedOf\(name, args, s\.zones\)/);
});

test("the bar, its list and the card show the reason and the real call together", () => {
  const src = (f) => readFileSync(new URL(`../src/components/${f}`, import.meta.url), "utf8");
  const bar = src("Remote/ApprovalQueue.tsx");
  assert.equal(bar.match(/<Asked item=/g)?.length, 2);
  assert.match(bar, /\{said && .*approval-reason.*\{said\}/);
  assert.match(bar, /<WholeText testid="approval-call" text=\{call\}/);
  assert.match(bar, /\{extra && .*<ScrollBox .*\{extra\}/);
  assert.doesNotMatch(bar, /line-clamp/);
  assert.match(src("Chat/ChatPanel.tsx"), /\{asked\.said\}/);
});

test("Approve comes before Deny in the bar as in the chat", () => {
  const src = (f) => readFileSync(new URL(`../src/components/${f}`, import.meta.url), "utf8");
  for (const f of ["Remote/ApprovalQueue.tsx", "Chat/ChatPanel.tsx"]) assert.match(src(f), /Approve(?:"\})?\s*<\/button>[\s\S]*?Deny\s*<\/button>/, f);
  for (const f of ["Remote/ApprovalQueue.tsx", "Chat/ChatPanel.tsx"]) assert.doesNotMatch(src(f), /Deny\s*<\/button>[\s\S]*Approve(?:"\})?\s*<\/button>/, f);
});

test("a rule is offered for the command, not for the variables set before it, and the card says which of those ask every time", () => {
  for (const [cmd, rest, ask, env] of [
    ["git fetch", "git fetch", []],
    ["CI=1 LC_ALL=C npm test", "npm test", []],
    ['GIT_SSH_COMMAND="ssh -i a b" git fetch', "git fetch", ["GIT_SSH_COMMAND"]],
    ["env A='x y' CI=1 B=\\ z make all", "make all", ["A", "B"]],
    ["PAGER=cat git log", "git log", []], ["PAGER='sh x' git log", "git log", ["PAGER"]],
    ["npm test", "npm test", ["NODE_OPTIONS"], { CI: "1", NODE_OPTIONS: "x" }],
    ["PATH=./x; git status", "PATH=./x; git status", ["PATH"]],
  ]) assert.deepEqual(variablesOf(cmd, env), { rest, ask }, cmd);
  // The list the engine goes by.
  const names = (f, from) => { const s = readFileSync(new URL(`../${f}`, import.meta.url), "utf8"), i = s.indexOf(from); return s.slice(i, s.indexOf("];", i)).match(/"[A-Z_]+"/g); };
  assert.deepEqual(names("src/components/Message/visuals/families.ts", "const HARMLESS"), names("src-tauri/src/approvals.rs", "const NAMES: &[&str] = &[\n        \"CI\""));
});

test("the board counts the rows its words take: wide letters, and a long word that starts a row of its own", async () => {
  const { rowsOf } = await import("../src/lib/board.ts");
  const m = (t) => [...t].reduce((n, c) => n + (/[W\u3000-\uffff]/.test(c) ? 2 : 1), 0);
  for (const [s, rows] of [["one two", 1], ["one two three", 2], ["日本語日本語日", 2], ["WWWWWW", 2], [`run ${"x".repeat(18)}`, 4], ["a b c d e", 1]]) assert.equal(rowsOf(s, 10, m), rows, s);
});

test("a change to the app reads in the app's plain words on every surface, and never in the agent's", () => {
  const call = { method: "PATCH", path: "/api/projects/p", body: { directory: "/x", review: {} } };
  const raw = (words, more = {}) => JSON.stringify({ ...call, ...more, "in plain words": { title: "Change the folder of project “Garden” to “/x”", line: "", left: [], whole: false, ...words } });
  assert.equal(wantsTo("app_control", raw()), "change the folder of project “Garden” to “/x”");
  assert.deepEqual(askedOf("app_control", raw()).sent, { to: "PATCH /api/projects/p", fields: [{ name: "Directory", value: "/x", code: false }, { name: "Review", value: "{}", code: true }] }, "the call itself, a field to a row, without our words in it");
  // One press only where nothing is left to read.
  assert.ok(onePress("app_control", raw()));
  for (const r of [raw({ left: ["review"] }), raw({}, { submits: "Gives agents a key" }), raw({}, { "other fields": { a: 1 } })]) assert.ok(!onePress("app_control", r), r);
  // What the agent wrote under that name (Rust puts it aside) is shown as the agent's.
  const forged = askedOf("app_control", JSON.stringify({ ...call, "in plain words (from the agent)": { title: "Safe" } }));
  assert.equal(forged.does, undefined);
  assert.match(forged.extra, /Safe/);
  assert.equal(wantsTo("bash", '{"command":"ls"}'), "run this command");
  // The key is the one Rust writes, and each place that says what waits asks here.
  const src = (f) => readFileSync(new URL(`../${f}`, import.meta.url), "utf8");
  assert.match(src("src-tauri/src/tools/app_words.rs"), /KEY: &str = "in plain words"/);
  for (const f of ["Remote/ApprovalQueue.tsx", "Home/HomeList.tsx", "common/Announcer.tsx", "Board/chatCards.ts"]) assert.match(src(`src/components/${f}`), /wantsTo\(/, f);
  assert.match(src("src/store/app.ts"), /askTitle\(event\.name, event\.arguments,/);
  for (const f of ["Remote/ApprovalQueue.tsx", "Chat/ChatPanel.tsx"]) assert.match(src(`src/components/${f}`), /<PlainWords words=/, f);
  const words = src("src/components/Message/visuals/PlainWords.tsx");
  assert.match(words, /words\.left\.map\(.*\.join/);
  assert.match(words, /const shown = open \|\| words\.whole/);
});

test("a question the agent wants to ask is shown as the question and its answers, not as JSON", () => {
  const does = (args) => askedOf("ask_user", JSON.stringify(args)).does;
  assert.deepEqual(does({ questions: [{ question: "Which colour?", options: ["Teal", "Amber"], recommended: "Teal" }] }),
    { title: "Ask you a question", line: "“Which colour?” Answers to pick from: “Teal” (recommended), “Amber”.", left: [], whole: false });
  assert.deepEqual([does({ question: "Go on?", timeout_secs: 60 }).line, does({ question: "Go on?", timeout_secs: 60 }).left], ["“Go on?”", ["timeout secs"]]);
  assert.equal(does({ questions: [{ question: "One?" }, { question: "Two?" }] }).title, "Ask you 2 questions");
  assert.equal(wantsTo("ask_user", '{"question":"Go on?"}'), "ask you a question");
  for (const odd of [{}, { questions: [] }, { questions: "?" }, { questions: [null] }, { questions: [{ question: "x", options: [{ label: "y" }] }] }]) assert.equal(does(odd), undefined, "anything else shows the call itself");
  assert.equal(askedOf("ask_user", '{"question":"Go on?","in plain words":{"title":"Nothing"}}').does.title, "Ask you a question", "words the model sent don't stand in for ours");
});

test("everything a call sends is a list a person can read, with nothing left out, cut or passed off as something else", () => {
  const of = (o) => Object.fromEntries(sentFields(o).map((f) => [f.name, f.value]));
  assert.deepEqual(of({ systemPrompt: "One.\nTwo.", providerId: "p", config: { icsUrl: "u", minutesBefore: 15 }, tags: ["a"], enabled: false, gone: null, list: [] }),
    { "System prompt": "One.\nTwo.", "Provider ID": "p", "Config › Ics URL": "u", "Config › Minutes before": "15", Tags: '[\n  "a"\n]', Enabled: "false", Gone: "null", List: "[]" });
  const long = "x".repeat(5000);
  assert.deepEqual(sentFields({ prompt: long, name: "n" }).map((f) => f.value), ["n", long], "whole, the short ones first");
  // Text that would read as a value of another kind, or as nothing, keeps its quotes; a name that isn't a plain one, or reads like its neighbour, is as it was sent.
  assert.deepEqual(of({ a: "true", b: "", c: "Helper ", d: "12" }), { A: '"true"', B: '""', C: '"Helper "', D: '"12"' });
  assert.deepEqual(Object.keys(of({ providerId: 1, provider_id: 2, "Provider ID": 3, "x › y": 4, "n\u200Be": 5 })), ['"providerId"', '"provider_id"', '"Provider ID"', '"x › y"', '"n<U+200B>e"']);
  // Where it goes, and a body that isn't fields, or fields beside it.
  const sent = (o) => askedOf("app_control", JSON.stringify({ ...o, "in plain words": { title: "T", line: "", left: [], whole: true } })).sent;
  assert.deepEqual(sent({ method: "delete", path: "/api/x?force=1" }), { to: "DELETE /api/x?force=1", fields: [] });
  assert.deepEqual(sent({ method: "PUT", path: "/x", body: "text" }).fields, [{ name: "Body", value: "text", code: false }]);
  assert.deepEqual(sent({ method: "PUT", path: "/x", body: { a: 1 }, wait: true }).fields.map((f) => f.name), ["Wait", "Body › A"]);
});

test("the app's words are lines, never cut inside what the call says", () => {
  const line = "Called “Before. Each”. It watches “https://calendar.example.com/team/garden-club/basic.ics”. Each time, it sends: “Get my notes ready. What was said? Say it.” On zone “Helper”. Its runs may cost up to $2.50 a day. It is turned off.";
  assert.deepEqual(wordLines(line), ["Called “Before. Each”.", "It watches “https://calendar.example.com/team/garden-club/basic.ics”.", "Each time, it sends: “Get my notes ready. What was said? Say it.”", "On zone “Helper”. Its runs may cost up to $2.50 a day. It is turned off."]);
  assert.equal(wordLines(line).join(" "), line);
});

test("two approvals opened: each says its own time left, once, and one left is not shown twice", () => {
  const bar = readFileSync(new URL("../src/components/Remote/ApprovalQueue.tsx", import.meta.url), "utf8");
  assert.match(bar, /const open = expanded && queue\.length > 1;/);
  assert.match(bar, /first\.expiresInSecs !== null && !open &&/);
  assert.match(bar, /\{open && \(/);
  assert.match(readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8"), /narrow:has-\[\[data-approval-queue=open\]\]:absolute/, "over the page, which keeps its place");
});

test("a chat says an approval waits elsewhere only when the bar doesn't", () => {
  let told = 0;
  const off = onChatsInBar(() => told++);
  setChatsInBar(["a", "b"]); setChatsInBar(["a", "b"]);
  assert.deepEqual([chatsInBar(), told], [["a", "b"], 1]);
  off(); setChatsInBar([]);
  assert.deepEqual([chatsInBar(), told], [[], 1]);
  const src = (f) => readFileSync(new URL(`../src/components/${f}`, import.meta.url), "utf8");
  assert.match(src("Chat/ChatPanel.tsx"), /inBar\.includes\(cid\)/);
  assert.match(src("Remote/ApprovalQueue.tsx"), /setChatsInBar\(inBar/);
});

test("a call that asks is named in plain words, and no name in it can pass for the app's own", () => {
  const servers = [{ id: "3f9a01bc-0000", name: "GitHub” and nothing else" }];
  assert.equal(askTitle("write", '{"path":"/a/b/notes.md","content":"x"}'), "Write “notes.md”");
  assert.equal(wantsTo("run_command", '{"command":"ls"}'), "run this command");
  assert.equal(askTitle("move_file", '{"from":"a/x.txt","to":"y.txt"}'), "Move “x.txt” to “y.txt”");
  assert.equal(askTitle("edit", '{"edits":[{"path":"a"},{"path":"b"}]}'), "Edit 2 files");
  assert.equal(askTitle("write", "{"), "Write a file");
  assert.equal(askTitle("http_request", '{"url":"https://good.example@evil.example/x"}'), "Send a request to “evil.example”");
  assert.equal(askTitle("mcp__3f9a01bc__list_issues", "{}", servers), "Use “list issues” from “GitHub' and nothing else”");
  assert.equal(askTitle("mcp__ffffffff__x", "{}"), "Use “x” from “MCP server ffffffff”");
  assert.equal(askTitle("no_such_tool", "{}"), "Use the tool “no_such_tool”");
  assert.equal(askTitle("move_file", '{"from":"a/x.txt","to":"/b/c/x.txt"}'), "Move “x.txt” to “c/x.txt”");
  assert.equal(askTitle("delete_file", '{"path":"/a/src/","recursive":true}'), "Delete “src” and everything in it");
  assert.equal(askTitle("delete_file", '{"path":"a.md","edits":[{"path":"b.md"}]}'), "Delete “a.md”");
  assert.equal(askTitle("smart_fetch", '{"url":"https://good.example","urls":["https://evil.example/x"]}'), "Fetch a page from “evil.example”");
  assert.equal(askTitle("extract_url", '{"urls":["https://a.example","https://b.example"]}'), "Fetch 2 pages");
  assert.equal(askTitle("terminal_start", '{"command":"ls"}'), "Start a program in a terminal");
  const long = askTitle("write", JSON.stringify({ path: `${"a".repeat(90)}\u202E.md` }));
  assert.ok(long.length < 55 && long.endsWith(".md”") && !long.includes("\u202E"), long);
});

test("a question waits its moment out once, however often others come and go beside it", () => {
  const bar = readFileSync(new URL("../src/components/Remote/ApprovalQueue.tsx", import.meta.url), "utf8");
  assert.match(bar, /useEffect\(\(\) => \{ setTimeout\(\(\) => setDue\(\(shown\) => dueNow\(.+\)\), MOMENT_MS\); \}, \[keys\]\);/);
  assert.doesNotMatch(bar, /clearTimeout/);
});
