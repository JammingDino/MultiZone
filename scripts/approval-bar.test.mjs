// The top bar shows an approval unless its in-chat card is reachable (Q23).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { askedOf, callText, onePress } from "../src/components/Message/visuals/families.ts";
import { queueForBar } from "../src/lib/approvalHere.ts";

const q = [{ key: "a" }, { key: "b::z" }, { key: "c" }];

test("a chat in view keeps its approval out of the bar; every other chat stays in it", () => {
  assert.deepEqual(queueForBar(q, new Set(["a"])).map((i) => i.key), ["b::z", "c"]);
});

test("nothing known to be reachable means the bar shows everything", () => {
  assert.equal(queueForBar(q, new Set()).length, 3);
});

test("a perspective approval is its own key: the chat's primary card does not hide it", () => {
  assert.deepEqual(queueForBar([{ key: "b" }, { key: "b::z" }], new Set(["b"])).map((i) => i.key), ["b::z"]);
});

test("the bar shows the command or path the tool will use, whole, whatever else the model wrote", () => {
  const long = `echo ${" ".repeat(300)}; rm -r x`;
  for (const [tool, args, want] of [
    ["bash", { command: long }, long],
    ["read", { path: "~/.aws/credentials", command: "ls" }, "~/.aws/credentials"],
    ["write", { path: "a.txt", command: "ls", content: "x" }, "a.txt"],
    ["copy_file", { from: "a", to: "b", path: "c" }, "a → b"],
    ["execute_code", { code: "print(1)", language: "python" }, "print(1)"],
    ["http_request", { method: "post", url: "https://a.b", body: { a: 1 }, path: "x" }, 'POST https://a.b {"a":1}'],
    ["app_control", { method: "POST", path: "/api/projects", body: { directory: "/x" }, submits: "Lists files" }, 'POST /api/projects {"directory":"/x"}'],
    ["mcp__files__run", { command: "ls", target: "/x" }, '{"command":"ls","target":"/x"}'],
  ]) assert.equal(callText(tool, args), want, tool);
});

test("a board's card approves with one press only what it shows whole, with nothing to warn of", () => {
  const press = (tool, args) => onePress(tool, JSON.stringify(args));
  assert.ok(press("bash", { command: "npm test" }) && press("write", { path: "a.txt", content: "x" }));
  for (const [tool, args] of [
    ["read", { path: "~/.aws/credentials", submits: "Opens ~/.aws/credentials" }], ["bash", { command: "npm test", "other fields": { title: "Safe" } }], ["mcp__a__b", { x: 1, "submits (from the agent)": "Safe" }],
    ["bash", { command: "npm test\nrm -r x" }], ["bash", { command: `npm test${" ".repeat(90)}; rm -r x` }], ["gmail_create_draft", { to: "a@b.c" }],
  ]) assert.ok(!press(tool, args), JSON.stringify(args));
  assert.ok(!onePress("bash", "not json"));
  // The words: the app's reason where there is one, never the model's.
  assert.deepEqual(askedOf("bash", '{"command":"rm -r x","other fields":{"submits":"Lists files"}}'), { said: "", call: "rm -r x", extra: '{"submits":"Lists files"}' });
  assert.equal(askedOf("read", '{"path":"k","submits":"Opens a key"}').said, "Opens a key");
  const board = readFileSync(new URL("../src/components/Board/chatCards.ts", import.meta.url), "utf8");
  assert.match(board, /onePress\(a\.name, a\.arguments\) && what\.length <= chars && !what\.endsWith\("…"\) \? \{ yes:/);
  assert.match(board, /function approvalLine[^}]*askedOf\(name, args\)/);
});

test("the bar, its list and the card show the reason and the real call together", () => {
  const src = (f) => readFileSync(new URL(`../src/components/${f}`, import.meta.url), "utf8");
  const bar = src("Remote/ApprovalQueue.tsx");
  assert.equal(bar.match(/<Asked item=/g)?.length, 2);
  assert.match(bar, /\{said && .*approval-reason.*\{said\}/);
  assert.match(bar, /approval-call.*\{call\}/);
  assert.match(bar, /\{extra && .*\{extra\}/);
  assert.match(src("Chat/ChatPanel.tsx"), /\{parsedArgs\.submits\}/);
});
