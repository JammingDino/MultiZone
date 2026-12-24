import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { build } from "esbuild";

const read = (p) => readFileSync(new URL(`../src/${p}`, import.meta.url), "utf8");

// The phone's board sheets took the class a cheat sheet's page already had: every cheat sheet tab was laid over its own
// buttons, with no columns and nothing to scroll.
test("a cheat sheet's page does not share its class with the phone's full-screen sheets", () => {
  assert.match(read("styles.css"), /\.mz-sheet \{ position: absolute/);
  assert.doesNotMatch(read("components/Study/StudyTab.tsx"), /className="mz-sheet\b/);
});

// A review open in the side pane heard the whole window: "1" in the quiz beside it graded the card that was turned.
test("a review hears its own keys, not the window's", () => {
  const panel = read("components/Workspace/StudyPanel.tsx");
  assert.match(panel, /\(keyScope \?\? own\)\.current;\s+target\?\.addEventListener\("keydown"/);
});

test("the study project in front is the open chat's, or the one a new chat starts in", async () => {
  const src = new URL("../src", import.meta.url).pathname;
  const { outputFiles } = await build({
    stdin: { contents: `export { studyInFront, inStudyProject } from "@/store/app";`, resolveDir: src, loader: "ts" },
    bundle: true, write: false, format: "esm", alias: { "@": src }, define: { "import.meta.env": "{}" }, loader: { ".css": "empty" }, logLevel: "silent",
  });
  globalThis.localStorage ??= { getItem: () => null, setItem() {}, removeItem() {}, key: () => null, length: 0 };
  globalThis.window = globalThis;
  globalThis.location = new URL("http://localhost/");
  globalThis.document = { visibilityState: "visible", hasFocus: () => true, addEventListener() {}, documentElement: { toggleAttribute() {}, setAttribute() {}, style: {} } };
  globalThis.addEventListener ??= () => {}; globalThis.removeEventListener ??= () => {};
  globalThis.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
  const { studyInFront, inStudyProject } = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].text).toString("base64"));
  const s = {
    projects: [{ id: "bio", studyMode: true }, { id: "work", studyMode: false }],
    chats: [{ id: "a", projectId: "bio" }, { id: "b", projectId: "work" }, { id: "c", projectId: null }],
    activeChatId: "a", newChatProjectId: null,
  };
  assert.equal(studyInFront(s), "bio");
  assert.equal(studyInFront({ ...s, activeChatId: "b", newChatProjectId: "bio" }), null); // the open chat decides
  assert.equal(studyInFront({ ...s, activeChatId: null, newChatProjectId: "bio" }), "bio");
  assert.equal(studyInFront({ ...s, activeChatId: null, newChatProjectId: "work" }), null);
  assert.equal(inStudyProject({ ...s, activeChatId: null, newChatProjectId: "bio" }), false);
  assert.equal(inStudyProject(s), true);
});

test("a notebook written up while its board is open takes the place of what it had drawn", async () => {
  const { asHeld } = await import("../src/lib/boardPages.ts"), { mergeKnown, sameList } = await import("../src/lib/boardLive.ts");
  const pages = [{ id: "nb-summary" }, { id: "nb-transcript" }], text = (n, s, pg = "nb-summary") => ({ t: "text", id: `n-${n}`, nb: "n", pg, x: 0, y: n, s });
  const before = asHeld([text(0, "Title"), text(1, "Lines", "nb-transcript"), text(2, "Readings")], pages);
  const mine = asHeld(before, pages), after = asHeld([text(0, "Title"), text(1, "Lines", "nb-transcript"), text(2, "The write-up"), text(3, "Readings")], pages);
  assert.ok(sameList(mine, before), "nothing done here: nothing to merge");
  const drawn = [...mine, { t: "stroke", p: [0, 0, 1] }]; // and with a line drawn meanwhile
  assert.deepEqual(mergeKnown(before, drawn, after).map((i) => i.s ?? "a line").sort(), ["Lines", "Readings", "The write-up", "Title", "a line"]);
});

test("a line found in Everything opens its board at that line", async () => {
  const { placeOf } = await import("../src/lib/boardSearch.ts"), t = (id, s) => ({ t: "text", id, x: 0, y: 0, s });
  const pages = [[t("n-0", "Study group"), { t: "stroke", p: [] }], [t("n-1", "Thanks for coming to the room"), t("n-2", "Tuesday at five in\nroom four")]];
  assert.deepEqual(placeOf(pages, "n-0", ["Room", "four"]), { page: 1, i: 1 }, "the passage starts at the title: the words say where");
  assert.deepEqual(placeOf(pages, "n-1"), { page: 1, i: 0 });
  assert.equal(placeOf(pages, "gone"), null);
});

test("a graded card leaves the queue by its id: news of the grade may have taken it out first, and the next one must not go", () => {
  const s = readFileSync(new URL("../src/components/Workspace/StudyPanel.tsx", import.meta.url), "utf8");
  assert.match(s, /const rest = \(q \?\? \[\]\)\.filter\(\(c\) => c\.id !== card\.id\)/);
});
