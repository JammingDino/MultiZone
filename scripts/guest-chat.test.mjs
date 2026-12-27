// A shared chat's guest page (src/guest/): what strangers and a model they steer write is drawn without running or
// fetching anything, an answer with nothing in it is not drawn at all, and what the browser remembers may be anything.
import test, { after } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createServer } from "vite";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { fromChat, onStream, sent, emptyAsk } from "../src/lib/hostAsk.ts";
import { thread, sameUnit } from "../src/guest/thread.ts";
import { parseWho, recall, remember } from "../src/guest/who.ts";

const vite = await createServer({ server: { middlewareMode: true, hmr: false, ws: false }, appType: "custom", ssr: { noExternal: ["react-syntax-highlighter"] }, logLevel: "error", optimizeDeps: { noDiscovery: true } });
after(() => vite.close());
const { GuestMarkdown } = await vite.ssrLoadModule("/src/guest/GuestMarkdown.tsx");
const { PersonAvatar } = await vite.ssrLoadModule("/src/components/Message/PersonAvatar.tsx");
const draw = (source) => renderToStaticMarkup(createElement(GuestMarkdown, { source }));

test("nothing written in the chat becomes markup, a script or a handler", () => {
  for (const bad of ["<script>alert(1)</script>", "<img src=x onerror=alert(1)>", "<iframe src=\"https://x.example\"></iframe>", "<style>@import 'https://x.example/a.css'</style>", "<svg/onload=alert(1)>", "**<b onclick=alert(1)>x</b>**"]) {
    const html = draw(bad);
    assert.doesNotMatch(html, /<(script|img|iframe|style|svg|b)\b/i, bad);
  }
});

test("only web and mail links open; the rest is their words", () => {
  for (const bad of ["javascript:alert(1)", "JaVaScRiPt:alert(1)", "data:text/html,<script>1</script>", "file:///etc/hosts", "vbscript:x", "multizone://run", "/api/guest/me", "//x.example/a"])
    assert.doesNotMatch(draw(`[words](${bad})`), /<a /, bad);
  assert.match(draw("[site](https://x.example/p)"), /<a href="https:\/\/x\.example\/p" target="_blank" rel="noopener noreferrer nofollow">site<\/a>/);
  assert.match(draw("[mail](mailto:a@x.example)"), /href="mailto:/);
});

test("a picture is never fetched: it is a link to it", () => {
  const html = draw("![a map](https://x.example/track.png?who=ana)\n\n![](data:image/png;base64,AAAA)");
  assert.doesNotMatch(html, /<img|src=/);
  assert.match(html, /<a href="https:\/\/x\.example\/track\.png\?who=ana"[^>]*>a map<\/a>/);
});

test("headings, lists, tables and code are drawn", () => {
  const html = draw("## Plan\n\n1. one\n2. two\n\n| a | b |\n|--|--|\n| 1 | 2 |\n\n```js\nlet x = 1;\n```");
  for (const part of ["<h2", "<ol", "<table", "<th", "mz-code", "copy"]) assert.ok(html.includes(part), part);
});

test("an answer or a formula nested thousands deep is its words, and never closes the page it is on", async () => {
  const deep = ">".repeat(5000) + " x";
  assert.ok(draw(deep).includes("&gt;".repeat(5000) + " x"));
  assert.match(readFileSync(new URL("../src/components/Renderers/Markdown.tsx", import.meta.url), "utf8"), /=>\s+markdownOr\(text/, "the host's own window draws it the same way");
  const { typesetIn } = await vite.ssrLoadModule("/src/lib/boardTex.ts"), el = {}, tex = "{".repeat(20000);
  typesetIn(el, tex);
  assert.equal(el.textContent, tex);
});

test("a code block that has only just opened is empty, here and in the app", () => {
  assert.doesNotMatch(draw("Here:\n\n```js"), /undefined/);
  assert.match(readFileSync(new URL("../src/components/Renderers/Markdown.tsx", import.meta.url), "utf8"), /code=\{codeOf\(children\)\}/, "the app's own draws it the same way");
});

test("an icon is looked up, never drawn as given", () => {
  for (const icon of ["<img src=x>", "constructor", "__proto__", "https://x.example/a.png", null, undefined]) {
    const html = renderToStaticMarkup(createElement(PersonAvatar, { id: "g", icon }));
    assert.match(html, /lucide-user/, String(icon));
    assert.doesNotMatch(html, /<img|x\.example/);
  }
  assert.match(renderToStaticMarkup(createElement(PersonAvatar, { id: "g", icon: "cat" })), /lucide-cat/);
});

const run = (evs, s = sent(emptyAsk)) => evs.reduce(onStream, s);
const start = { type: "assistant_start", messageId: "a" };
const call = { type: "tool_call_start", name: "smart_search" };
const blank = (units) => units.filter((u) => u.kind === "agent" && !u.blocks.length && !u.thinking);

test("no answer is ever an empty bubble", () => {
  const ends = [{ type: "done" }, { type: "cancelled" }, { type: "error", message: "offline" }];
  for (const end of ends) {
    // Stopped or failed before a word: nothing is left. Stopped after a step: the step is.
    const none = run([start, end]);
    assert.deepEqual(thread(none.msgs, none.busy), [], end.type);
    const some = run([start, call, end]);
    assert.deepEqual(thread(some.msgs, some.busy).map((u) => u.blocks), [[{ kind: "steps", id: "a:s", names: ["smart_search"] }]], end.type);
  }
  // Steps the host keeps to itself come as an empty message: it is not drawn.
  assert.deepEqual(fromChat({ messages: [{ id: "a", role: "assistant", content: "", steps: [] }, { id: "b", role: "assistant", content: "<think>x" }] }).msgs, []);
  // While it is answering, an answer with nothing yet says so.
  for (const s of [run([]), run([start]), run([start, { type: "token", delta: "  \n" }]), run([start, { type: "token", delta: "<think>hm" }])]) {
    const units = thread(s.msgs, s.busy);
    assert.equal(units.length, 1);
    assert.equal(units[0].thinking, true);
    assert.equal(blank(units).length, 0);
  }
});

test("one answer's steps and words stay together, in order, and a running step says so", () => {
  const saved = (id, content, steps = []) => ({ type: "assistant_saved", message: { id, role: "assistant", content, steps } });
  let s = run([start, call, saved("a", "", ["smart_search"]), { type: "assistant_start", messageId: "b" }, call, saved("b", "", ["web_search"])]);
  let [turn, ...rest] = thread(s.msgs, s.busy);
  assert.equal(rest.length, 0);
  assert.deepEqual(turn.blocks.map((b) => b.names), [["smart_search", "web_search"]]);
  assert.deepEqual([turn.running, turn.thinking], [true, false]);
  s = run([{ type: "assistant_start", messageId: "c" }, { type: "token", delta: "Found it." }], s);
  [turn] = thread(s.msgs, s.busy);
  assert.deepEqual(turn.blocks.map((b) => b.kind), ["steps", "text"]);
  assert.deepEqual([turn.running, turn.thinking], [false, false]);
  assert.equal(sameUnit(turn, thread(s.msgs, s.busy)[0]), true);
  assert.equal(sameUnit(turn, thread(run([{ type: "token", delta: "!" }], s).msgs, true)[0]), false);
});

test("who said it: two guests of one name stay apart, and none is the host", () => {
  const s = fromChat({ messages: [{ id: "1", role: "user", content: "a", author: "Ana", authorId: "g1", authorIcon: "cat" }, { id: "2", role: "user", content: "b", author: "Ana", authorId: "g2" }, { id: "3", role: "user", content: "c", author: null }] });
  assert.deepEqual(s.msgs.map((m) => [m.who, m.authorId, m.icon]), [["Ana", "g1", "cat"], ["Ana", "g2", undefined], ["Host", undefined, undefined]]);
});

test("what the browser remembers may be missing, blocked or nonsense", () => {
  assert.deepEqual(parseWho('{"name":"Ana","icon":"cat"}'), { name: "Ana", icon: "cat" });
  for (const raw of [null, "", "{", "7", '{"name":5,"icon":{}}']) assert.deepEqual(parseWho(raw), { name: "", icon: "person" });
  globalThis.localStorage = { getItem() { throw new Error("blocked"); }, setItem() { throw new Error("blocked"); }, removeItem() { throw new Error("blocked"); } };
  assert.equal(recall("x"), null);
  assert.doesNotThrow(() => { remember("x", "1"); remember("x", null); });
});

test("a board's guest sees the question and the answer's words as they come, not after its last one", () => {
  const src = readFileSync(new URL("../src/guest/board.ts", import.meta.url), "utf8");
  assert.match(src, /ask = onStream\(ask, event\)/);
  assert.match(src, /askTimer \|\|= window\.setTimeout/, "a timer put off by every word never fires while words come");
});

test("the host is not promised charts that a guest's page doesn't draw", () => {
  const src = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8");
  assert.doesNotMatch(src("guest/GuestMarkdown.tsx") + src("guest/units.tsx"), /ChartBlock/);
  assert.match(src("components/Chat/ShareChat.tsx"), /Guests see that it made one, not the chart itself/);
});
