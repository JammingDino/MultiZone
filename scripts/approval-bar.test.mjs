// The top bar shows an approval unless its in-chat card is reachable (Q23).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { callText } from "../src/components/Message/visuals/families.ts";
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
    ["http_request", { method: "post", url: "https://a.b", path: "x" }, "POST https://a.b"],
    ["app_control", { method: "POST", path: "/api/projects", body: { directory: "/x" }, submits: "Lists files" }, 'POST /api/projects {"directory":"/x"}'],
    ["mcp__files__run", { command: "ls", target: "/x" }, '{"command":"ls","target":"/x"}'],
  ]) assert.equal(callText(tool, args), want, tool);
});

test("the bar, its list and the card show the reason and the real call together", () => {
  const src = (f) => readFileSync(new URL(`../src/components/${f}`, import.meta.url), "utf8");
  const bar = src("Remote/ApprovalQueue.tsx");
  assert.equal(bar.match(/<Asked item=/g)?.length, 2);
  assert.match(bar, /\{said && .*approval-reason.*\{said\}/);
  assert.match(bar, /\{callText\(item\.tool, args\)\}/);
  assert.match(src("Chat/ChatPanel.tsx"), /\{parsedArgs\.submits\}/);
});
