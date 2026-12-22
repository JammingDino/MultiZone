// Boards: what used to lose a drawing. The gestures themselves need a browser, so those are wiring checks; the rest runs.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import * as B from "../src/lib/board.ts";
import { SOUND_MAX, recordSound } from "../src/lib/boardSound.ts";

const src = (p) => readFileSync(new URL(`../src/${p}`, import.meta.url), "utf8");
const body = (s, head) => { const i = s.indexOf(head); assert.ok(i >= 0, head); return s.slice(i, s.indexOf("\n  };", i)); };

test("a line moved, turned, scaled or half rubbed out takes no more room in the save than it did", async () => {
  const { turnItems, rotateAbout } = await import("../src/lib/boardStyle.ts");
  const line = { t: "stroke", c: "ink", w: 2, p: Array.from({ length: 60 }, (_, i) => [+(i * 1.237).toFixed(3), +(Math.sin(i) * 9).toFixed(3), 0.52]).flat() }, size = JSON.stringify(line).length;
  let far = line;
  for (let i = 0; i < 200; i++) far = B.moveItem(far, 1 / 3, -1 / 7);
  far.p.forEach((n, i) => i % 3 < 2 && assert.ok(Math.abs(n - line.p[i] - (i % 3 ? -200 / 7 : 200 / 3)) < 0.1, "and 200 small moves add up to the same place"));
  for (const it of [far, B.scaleItem(line, 1.37, 1.37, 3, 4), rotateAbout(line, 1, 2, 0.3), turnItems([line], [0])[0], ...B.erasePart([line], 30, 0, 12)]) assert.ok(JSON.stringify(it).length < size * 1.25, `${JSON.stringify(it).length} from ${size}`);
});

test("a page change, presenting or a closed tab first puts down what is half done, on its own page", () => {
  const s = src("components/Board/BoardTab.tsx");
  for (const [head, moves] of [["const goPage = ", "lists.current[cur.current] ="], ["const setPageList = ", "lists.current[cur.current] ="], ["const startPresent = ", "presenting.current = true"]]) {
    const b = body(s, head), at = b.indexOf("wrapUpRef.current()");
    assert.ok(at > 0 && at < b.indexOf(moves), `${head} wraps up before it moves on`);
  }
  assert.match(body(s, "const wrapUp = "), /letGo\(\);\s+finishEdit\(editNow\.current\)/);
  assert.match(s, /wrapUpRef\.current\(\); \/\/ the tab closed/);
  assert.match(s, /!saveTimer\.current && !closed\.current\) saveTimer\.current = window\.setTimeout\(save, 5000\)/, "a failed save is not tried again once the tab is closed, over what was drawn since");
  assert.match(s, /closed\.current = true;\s+void un/);
});

test("a tab left behind another gives its pixels back, and has them again before it is seen", () => {
  const s = src("components/Board/BoardTab.tsx");
  assert.match(s, /asleep\.current = true;\s+scene\.current\?\.clear\(\);\s+inkLine\.current\?\.size\(0, 0\);\s+if \(canvasRef\.current\) canvasRef\.current\.width = canvasRef\.current\.height = 0;/); // that `clear` gives every tile back: board-tiles.test.mjs
  assert.match(s, /useLayoutEffect\(\(\) => \{\s+if \(inView\) \{ if \(asleep\.current\) wake\.current\(\); return; \}/);
});

test("a guest's drag ends before a button or a key changes the page, and what the host locked can't be picked or rubbed out", () => {
  const s = src("guest/board.ts");
  assert.match(s, /onclick = \(\) => \{ letGo\(\); run\(\); \}/);
  assert.match(s, /=== "z"\) \{ e\.preventDefault\(\); letGo\(\); step\(/);
  assert.match(s, /!it\.lk && hits\(/);
  const locked = { t: "stroke", c: "ink", w: 4, p: [0, 0, 0.5, 100, 0, 0.5], lk: true }, all = [locked, { ...locked, lk: undefined }];
  assert.deepEqual(B.eraseAt(all, 50, 0, 1), [locked]);
});

test("a recording that reaches the most a board holds stops there and is kept, and a stop always hands over the sound and the microphone", () => {
  const made = [];
  globalThis.MediaRecorder = class {
    static isTypeSupported = (t) => t === "audio/webm";
    state = "inactive"; mimeType = "audio/webm";
    constructor(_s, o) { this.o = o; made.push(this); }
    start() { this.state = "recording"; }
    stop() { this.state = "inactive"; this.ondataavailable({ data: new Blob(["end"]) }); this.onstop(); }
  };
  let let_go = 0, full = 0, kept = null;
  const r = recordSound({ getTracks: () => [{ stop: () => let_go++ }] }, () => { full++; r.stop(); }, (b) => { kept = b; });
  assert.ok(made[0].o.audioBitsPerSecond <= 48_000);
  const five = new Blob([new Uint8Array(5_000_000)]);
  for (let i = 0; i < 3; i++) r.ondataavailable({ data: five });
  assert.deepEqual([full, kept], [0, null]);
  r.ondataavailable({ data: five });
  assert.deepEqual([full, let_go, kept.size, kept.type], [1, 1, 20_000_003, "audio/webm"]);
  assert.ok((SOUND_MAX * 4) / 3 < 24 * 1024 * 1024, "as base64 it fits what the app keeps");
});

test("one undo too many on a new page: Redo brings the page back, with what was drawn on it", async () => {
  const src = (await import("node:fs")).readFileSync(new URL("../src/components/Board/BoardTab.tsx", import.meta.url), "utf8");
  const at = src.indexOf("pageStep.current = (id, back) =>"), fn = src.slice(at, src.indexOf("const renamePage", at));
  assert.match(fn, /const later = redo\.current;\s*if \(!back\) \{ addPage\(id\); redo\.current = later; return; \}/);
  assert.match(fn, /redo\.current = \[\.\.\.later, \{ b: \[\], a: \[\], page: id \}\]/);
  assert.match(src, /onAdd=\{\(\) => addPage\(\)\}/, "the click is not taken for the page's id");
});
