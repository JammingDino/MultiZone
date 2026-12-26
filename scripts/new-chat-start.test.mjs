// "New chat with this zone" and a saved run open a chat, whatever the home screen last started (T183): with Side by side
// still picked the zone was ignored, and a board, goal or research would have been made of the prompt.
import test from "node:test";
import assert from "node:assert/strict";
import { build } from "esbuild";

const src = new URL("../src", import.meta.url).pathname;
const { outputFiles } = await build({
  stdin: { contents: `export { useApp } from "@/store/app"; export { getUi, setUi } from "@/lib/uiState"; export { initialLayout, navigate } from "@/lib/tabLayout";`, resolveDir: src, loader: "ts" },
  bundle: true, write: false, format: "esm", alias: { "@": src }, define: { "import.meta.env": "{}" }, loader: { ".css": "empty" }, logLevel: "silent",
});
const store = new Map();
Object.defineProperty(globalThis, "localStorage", { configurable: true, value: { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v), removeItem: (k) => store.delete(k), key: (i) => [...store.keys()][i] ?? null, get length() { return store.size; } } });
globalThis.window = globalThis;
globalThis.location = new URL("http://localhost/");
globalThis.document = { visibilityState: "visible", hasFocus: () => true, addEventListener() {}, documentElement: { toggleAttribute() {}, setAttribute() {}, style: {} } };
globalThis.addEventListener ??= () => {}; globalThis.removeEventListener ??= () => {};
globalThis.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
let rows = [{ id: "a" }, { id: "b" }];
globalThis.__TAURI_INTERNALS__ = { invoke: async (cmd) => (cmd === "list_chats" ? rows : null), transformCallback: () => 0 };
const { useApp, getUi, setUi, initialLayout, navigate } = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].text).toString("base64"));

const after = (start, ...how) => { useApp.setState({ researchArmed: start === "research" }); setUi("home.start", start === "research" ? "chat" : start); useApp.getState().triggerNewChat(...how); return useApp.getState().researchArmed ? "research" : getUi("home.start"); };

test("a zone or a prompt starts a chat", () => {
  for (const start of ["side", "research", "goal", "board", "meeting", "chat"]) {
    assert.equal(after(start, null, { zoneId: "z" }), "chat", start);
    assert.equal(after(start, null, { draft: "Sum this up" }), "chat", start);
  }
  assert.equal(useApp.getState().homeScreenDraft, "Sum this up");
});
test("New chat alone keeps a way to chat that was picked, never a board, goal or recording (T369); a picture alone keeps the words too", () => {
  for (const start of ["side", "research"]) assert.equal(after(start, null), start);
  for (const start of ["goal", "board", "meeting"]) assert.equal(after(start, null), "chat", start);
  assert.equal(after("side", undefined, { attachments: [] }), "side");
  assert.equal(useApp.getState().homeScreenDraft, "Sum this up");
});
test("a chat deleted while a board is in front leaves the side panes about none, not empty (T369)", async () => {
  const s = useApp.getState();
  await s.refreshChats();
  s.updateTabLayout(() => navigate(navigate(initialLayout(), "chat:a", "tab"), "board:x", "tab"));
  useApp.setState({ activeChatId: "a" });
  rows = [{ id: "b" }]; await s.refreshChats();
  assert.equal(useApp.getState().activeChatId, null);
});
test("leaving the home screen on a phone lets go of Research", async () => {
  const { readFileSync } = await import("node:fs");
  const box = readFileSync(new URL("../src/components/Home/StartBox.tsx", import.meta.url), "utf8");
  assert.match(box, /useEffect\(\(\) => \(\) => \{ if \(phoneNow\(\)\) useApp\.getState\(\)\.setResearchArmed\(false\); \}, \[\]\);/);
});
