// A window left open all day keeps what is on screen and what was used last, not everything it ever showed (T235).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { build } from "esbuild";

const root = new URL("..", import.meta.url).pathname, src = root + "src";
const pdfs = (globalThis.__pdfs = { open: 0 });
const { outputFiles } = await build({
  stdin: { contents: `export { useApp } from "@/store/app"; export { watchChat } from "@/lib/streamDrain"; export { holdPictures, pdfDoc } from "@/components/Board/sharpPdf"; export { knownPicture, hires } from "@/components/Board/paint"; export { goalFor, autoFor } from "@/components/Board/chatCards"; export { photoOf } from "@/components/Board/notebook/shared"; export { load, cached } from "@/components/Chat/PromptHighlight";`, resolveDir: src, loader: "ts" },
  bundle: true, write: false, format: "esm", alias: { "@": src }, define: { "import.meta.env": "{}" }, loader: { ".css": "empty", ".md": "text" }, external: ["mermaid", "function-plot"], logLevel: "silent",
  plugins: [{ name: "pdf", setup: (b) => { b.onResolve({ filter: /^(pdfjs-dist|react-dom\/server)$/ }, () => ({ path: "pdf", namespace: "fake" })); b.onLoad({ filter: /./, namespace: "fake" }, () => ({ contents: `export const renderToStaticMarkup = 0, GlobalWorkerOptions = {}, getDocument = () => (__pdfs.open++, { promise: Promise.resolve({ destroy: async () => { __pdfs.open--; } }) });` })); } }],
});
const disk = new Map(), g = globalThis;
Object.defineProperty(g, "localStorage", { configurable: true, value: { getItem: (k) => disk.get(k) ?? null, setItem: (k, v) => disk.set(k, v), removeItem: (k) => disk.delete(k), key: (i) => [...disk.keys()][i] ?? null, get length() { return disk.size; } } });
const asked = {}, answers = {}, heard = {};
let decoded = 0;
g.window = g;
g.location = { hash: "", search: "", protocol: "tauri:", port: "", origin: "tauri://localhost", href: "tauri://localhost/", hostname: "localhost" };
g.document = { visibilityState: "visible", hasFocus: () => true, addEventListener() {}, createElement: () => ({ style: {}, setAttribute() {}, getContext: () => null }), documentElement: { toggleAttribute() {}, setAttribute() {}, style: {} } };
g.addEventListener ??= () => {}; g.removeEventListener ??= () => {};
g.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
delete g.MessageChannel; const every = setInterval; g.setInterval = (...a) => every(...a).unref(); // or the page's own port and clocks keep the run alive
const once = setTimeout; g.setTimeout = (f, ms, ...a) => { const t = once(f, ms, ...a); if (ms >= 10_000) t.unref(); return t; }; // nor its half-minute timers
g.DOMParser = class {};
g.Image = class { naturalWidth = 1568; naturalHeight = 1000; constructor() { decoded++; } };
g.__pdfUrl = (p) => "x:" + p;
const file = `${tmpdir()}/long-day-${process.pid}.mjs`; // a file, not a data: address: a failure would print all of it
writeFileSync(file, outputFiles[0].text);
const calls = [];
g.__TAURI_INTERNALS__ = {
  transformCallback: (f) => calls.push(f) - 1, convertFileSrc: (p, s) => `${s}://${p}`,
  invoke: async (c, a) => { asked[c] = (asked[c] ?? 0) + 1; if (c === "plugin:event|listen") { (heard[a.event] ??= []).push(calls[a.handler]); return 1; } return answers[c]?.(a) ?? []; },
};
const { useApp, watchChat, holdPictures, pdfDoc, knownPicture, hires, goalFor, autoFor, photoOf, load, cached } = await import(file);
rmSync(file);
const wait = (ms = 5) => new Promise((r) => setTimeout(r, ms)), say = (event, payload) => heard[event].forEach((f) => f({ event, payload }));
const answer = (chat, id) => ({ type: "assistant_saved", message: { id, chatId: chat, role: "assistant", content: "[]", toolCalls: null, createdAt: 1 } });

test("a chat answered while nobody has it open lets its messages go; one on screen, one being written and what was typed stay", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const m = { id: "m", role: "assistant", content: "[]" };
  useApp.setState({ messagesByChat: { auto: [m], card: [m], busy: [m] }, streamingByChat: { busy: { content: "half" } }, checkpointsByChat: { auto: [] } });
  disk.set("ui.draft.auto", '"not sent"');
  const off = watchChat("card");
  useApp.getState().applyStreamEvent("auto", { type: "done" });
  assert.ok(useApp.getState().messagesByChat.auto, "a board's card may still read it");
  t.mock.timers.tick(30_000);
  const s = useApp.getState();
  assert.deepEqual(Object.keys(s.messagesByChat).sort(), ["busy", "card"]);
  assert.deepEqual(Object.keys(s.checkpointsByChat), []);
  assert.equal(s.streamingByChat.busy.content, "half");
  assert.equal(disk.get("ui.draft.auto"), '"not sent"');
  off();
});

test("an answer in a chat nobody has read asks for nothing to revert; one on screen, or read before, does", async () => {
  const done = async (chat) => { const n = asked.list_checkpoints ?? 0; useApp.getState().applyStreamEvent(chat, { type: "done" }); await wait(); return (asked.list_checkpoints ?? 0) - n; };
  useApp.setState({ turnChangesByChat: { before: [] } });
  const off = watchChat("seen");
  assert.deepEqual([await done("unread"), await done("seen"), await done("before")], [0, 1, 1]);
  off();
});

test("the speed of the last 500 answers is kept, not of every one", () => {
  for (let i = 0; i < 510; i++) {
    useApp.getState().applyStreamEvent("a", { type: "assistant_start", messageId: `s${i}` });
    useApp.getState().applyStreamEvent("a", answer("a", `s${i}`));
  }
  const kept = Object.keys(useApp.getState().statsByMessage);
  assert.equal(kept.length, 500);
  assert.equal(kept.at(-1), "s509");
});

test("chats with the same skills share one list", async () => {
  answers.list_skill_commands = ({ chatId }) => [{ name: chatId === "own" ? "mine" : "pdf", description: "x" }];
  for (const c of ["a", "b", "c", "own"]) load(c);
  await wait(20);
  assert.deepEqual([cached.size, new Set(cached.values()).size], [4, 2]);
  assert.equal(cached.get("own")[0].name, "mine");
});

test("a closed board's PDFs are closed and its oldest pictures go; an open board's stay", async () => {
  const pics = (n, k) => Array.from({ length: n }, (_, i) => ({ t: "image", x: 0, y: 0, w: 1, h: 1, src: `${k}${i}`, pdf: `${k}.pdf`, pn: i }));
  const a = pics(40, "a"), b = pics(5, "b"), show = (l) => l.forEach((i) => knownPicture(i.src, "data:"));
  const closeA = holdPictures(() => a), closeB = holdPictures(() => b);
  show(b); show(a);
  await pdfDoc("a.pdf"); await pdfDoc("b.pdf"); hires.set("a.pdf|1", {}); hires.set("b.pdf|1", {});
  closeA(); await wait();
  assert.equal(pdfs.open, 1);
  assert.deepEqual([...hires.keys()], ["b.pdf|1"]);
  decoded = 0; show(b);
  assert.equal(decoded, 0, "what an open board shows is never let go");
  show(a);
  assert.equal(decoded, 10, "30 of the 40 are still there for going back");
  closeB(); await wait();
  assert.deepEqual([pdfs.open, hires.size], [0, 0]);
});

test("goals and automations that change while no board is open are read once a board shows them", async () => {
  answers.get_goal = ({ id }) => ({ goal: { id }, items: [], cards: [] });
  goalFor("g"); autoFor("t");
  await wait(20);
  const goals = asked.get_goal, runs = asked.list_trigger_runs;
  assert.ok(goals && runs);
  for (let i = 0; i < 3; i++) { say("goals-changed", { id: "g" }); say("triggers-changed", { id: "t" }); await wait(200); }
  assert.deepEqual([asked.get_goal, asked.list_trigger_runs], [goals, runs]);
  goalFor("g"); goalFor("g"); autoFor("t"); autoFor("t");
  assert.deepEqual([asked.get_goal, asked.list_trigger_runs], [goals + 1, runs + 1]);
});

test("a notebook keeps its last 40 photos", async () => {
  answers.get_notebook_photo = () => ({ src: "data:" });
  for (let i = 0; i < 41; i++) await photoOf("n", `p${i}`);
  const n = asked.get_notebook_photo;
  await photoOf("n", "p1");
  assert.equal(asked.get_notebook_photo, n, "still here");
  await photoOf("n", "p0");
  assert.equal(asked.get_notebook_photo, n + 1, "the oldest was let go");
});

test("answers kept drawn stay under what the last 12 chats need", () => {
  assert.equal(+/PARSED_MAX = ([\d_]+)/.exec(readFileSync(src + "/components/Renderers/Markdown.tsx", "utf8"))[1].replaceAll("_", ""), 600_000);
});
